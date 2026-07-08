# SPDX-FileCopyrightText: 2024-2025 Akira Komamura
# SPDX-License-Identifier: Unlicense
{
  inputs = {
    flake-parts.url = "github:hercules-ci/flake-parts";
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    # systems.url = "github:nix-systems/default";

    treefmt-nix.url = "github:numtide/treefmt-nix";

    rust-overlay.url = "github:oxalica/rust-overlay";
    crane.url = "github:ipetkov/crane";
  };

  # Add settings for your binary cache.
  # nixConfig = {
  #   extra-substituters = [
  #   ];
  #   extra-trusted-public-keys = [
  #   ];
  # };

  outputs =
    inputs@{ nixpkgs, flake-parts, ... }:
    let
      # For details on these options, See
      # https://github.com/oxalica/rust-overlay?tab=readme-ov-file#cheat-sheet-common-usage-of-rust-bin
      #
      # Channel of the Rust toolchain (stable or beta).
      rustChannel = "stable";
      # Version (latest or specific date/semantic version)
      rustVersion = "latest";
      # Profile (default or minimal)
      rustProfile = "default";
      microkit-version = "2.2.0";
      mkSdk =
        pkgs:
        pkgs.fetchzip {
          url = "https://github.com/seL4/microkit/releases/download/${microkit-version}/microkit-sdk-${microkit-version}-linux-x86-64.tar.gz";
          hash = "sha256-dxPu2Q01qjKhME6Z6kgG4ASDUe12ytZmh5tCtFva/L0=";
        };
    in
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = nixpkgs.lib.systems.flakeExposed;

      imports = [
        inputs.treefmt-nix.flakeModule
      ];

      perSystem =
        {
          config,
          system,
          pkgs,
          lib,
          craneLib,
          commonArgs,
          ...
        }:
        let
          # Only keeps markdown files
          fiFileFilter = path: _type: builtins.match ".*fi$" path != null;
          fisFileFilter = path: _type: builtins.match ".*fis$" path != null;
          # UPPAAL artefacts: snapshot fixtures for `--emit=uppaal`
          # integration tests, and the hand-written reference models
          # used by the echo-server playground.
          xmlFileFilter = path: _type: builtins.match ".*\\.xml$" path != null;
          qFileFilter = path: _type: builtins.match ".*\\.q$" path != null;
          # Hand-written C driver sources paired with a PD's `.h` import
          # (e.g. eth.h/eth.c under tests/datadiode) — needed by
          # `--emit=img`/`test_emit_img`, which cross-compiles and links
          # them alongside the generated unit.
          cFileFilter = path: _type: builtins.match ".*\\.c$" path != null;
          hFileFilter = path: _type: builtins.match ".*\\.h$" path != null;

          fiduciaOrCargo =
            path: type:
            (fiFileFilter path type)
            || (fisFileFilter path type)
            || (xmlFileFilter path type)
            || (qFileFilter path type)
            || (cFileFilter path type)
            || (hFileFilter path type)
            || (craneLib.filterCargoSources path type);
        in
        {
          _module.args = {
            pkgs = import nixpkgs {
              inherit system;
              overlays = [ inputs.rust-overlay.overlays.default ];
            };
            craneLib = (inputs.crane.mkLib pkgs).overrideToolchain (
              pkgs: pkgs.rust-bin.${rustChannel}.${rustVersion}.${rustProfile}
            );
            commonArgs = {
              # Depending on your code base, you may have to customize the
              # source filtering to include non-standard files during the build.
              # See
              # https://crane.dev/source-filtering.html?highlight=source#source-filtering
              src = lib.cleanSourceWith {
                src = ./.; # The original, unfiltered source
                filter = fiduciaOrCargo;
                name = "source"; # Be reproducible, regardless of the directory name
              };

              nativeBuildInputs = with pkgs; [
                pkgsCross.aarch64-embedded.stdenv.cc.bintools
                pkgsCross.aarch64-embedded.stdenv.cc
                pkg-config
              ];

            };
          };

          # Build the executable package.
          packages.default = craneLib.buildPackage {
            src = lib.cleanSourceWith {
              src = ./.; # The original, unfiltered source
              filter = fiduciaOrCargo;
              name = "source"; # Be reproducible, regardless of the directory name
            };
            MICROKIT_SDK = mkSdk pkgs;

            cargoArtifacts = craneLib.buildDepsOnly commonArgs;
          };
          checks = {
            # Include the final binary build so `nix flake check` is complete.
            inherit (config.packages) default;

            clippy = craneLib.cargoClippy (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                cargoClippyExtraArgs = "-- -D warnings";
              }
            );
            doc = craneLib.cargoDoc (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
              }
            );

            # Check formatting
            fmt = craneLib.cargoFmt (commonArgs);

            # All tests — unit + integration + doc.
            # Requires MICROKIT_SDK (for lower::tests and the integration
            # suite). `test_emit_img` shells out to the AArch64
            # cross-compiler via the GCC/LD env vars. Hardcoded to the
            # cross package's absolute store paths rather than bare names:
            # a bare `LD` collides with the name nixpkgs' own cc-wrapper
            # setup hooks manage internally, and this derivation also
            # needs a *native* toolchain to build the Rust test binaries —
            # whichever cc-wrapper's hook runs last silently overwrites the
            # derivation's `LD` with the host's own binutils, so the
            # linker actually invoked at test time was the generic host
            # `ld.bfd`, not the AArch64 cross linker (surfaced as "ld.bfd:
            # ...: Relocations in generic ELF (EM: 183)"). Absolute paths
            # bypass PATH lookup and the hook override entirely. The test
            # skips itself if unset.
            tests = craneLib.cargoTest (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                MICROKIT_SDK = mkSdk pkgs;
                GCC = "${pkgs.pkgsCross.aarch64-embedded.stdenv.cc}/bin/aarch64-none-elf-gcc";
                LD = "${pkgs.pkgsCross.aarch64-embedded.stdenv.cc.bintools.bintools}/bin/aarch64-none-elf-ld";
              }
            );
          };
          devShells.default = craneLib.devShell {
            packages =
              (commonArgs.nativeBuildInputs or [ ])
              ++ (commonArgs.buildInputs or [ ])
              ++ [
                pkgs.rust-analyzer-unwrapped
                pkgs.scc # SLOC counting for scripts/sloc.py, used by metrics.yml
              ];

            RUST_SRC_PATH = "${
              pkgs.rust-bin.${rustChannel}.${rustVersion}.rust-src
            }/lib/rustlib/src/rust/library";
            MICROKIT_SDK = mkSdk pkgs;
          };
          /*
            formatter.default = craneLib.cargoClippy (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
              }
            );
          */
        };
    };
}
