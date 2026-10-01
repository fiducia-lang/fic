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
      # filib, linked into every Pancake image, is built for this target.
      rustTargets = [ "aarch64-unknown-none" ];
      microkit-version = "2.3.0";
      mkSdk =
        pkgs:
        pkgs.fetchzip {
          url = "https://github.com/seL4/microkit/releases/download/${microkit-version}/microkit-sdk-${microkit-version}-linux-x86-64.tar.gz";
          hash = "sha256-95nmS3e2Y0Mu3SC5Yy7lMDabyhEw7vjgwGMJpXAz4Hs=";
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
          # Pancake sources (`demo/pingpongpan/*.pnk`), read by the front end.
          pnkFileFilter = path: _type: builtins.match ".*\\.pnk$" path != null;

          fiduciaOrCargo =
            path: type:
            (fiFileFilter path type)
            || (fisFileFilter path type)
            || (xmlFileFilter path type)
            || (qFileFilter path type)
            || (cFileFilter path type)
            || (hFileFilter path type)
            || (pnkFileFilter path type)
            || (craneLib.filterCargoSources path type);
        in
        {
          _module.args = {
            pkgs = import nixpkgs {
              inherit system;
              overlays = [ inputs.rust-overlay.overlays.default ];
            };
            craneLib = (inputs.crane.mkLib pkgs).overrideToolchain (
              pkgs:
              pkgs.rust-bin.${rustChannel}.${rustVersion}.${rustProfile}.override {
                targets = rustTargets;
              }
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
            # `checks.tests` (below) is the authoritative test gate, and it's
            # the one provisioned with libclang for parser/foreign.rs's C reader
            # (#351). Crane's own default check phase would otherwise run
            # `cargo test` a second time here, without that provisioning —
            # skip it rather than duplicate the provisioning too.
            doCheck = false;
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
            # cross-compiler via the GCC/LD env vars.
            #
            # Setting GCC/LD as plain derivation attrs doesn't survive to
            # the actual test run, absolute path or not: this derivation
            # also needs a *native* x86_64 toolchain to link the test
            # binaries themselves, and that toolchain's cc-wrapper setup
            # hook runs (during the generic build's setup phase, after
            # derivation attrs are placed in the environment) an
            # unconditional `export LD=<host ld>`, clobbering ours no
            # matter its value. Observed as every test run linking against
            # `.../binutils-2.46/bin/ld.bfd` (the generic host linker) and
            # failing on AArch64 relocations it can't process
            # ("Relocations in generic ELF (EM: 183)"), even after
            # switching to an absolute cross-linker path.
            #
            # Fix: force the values via `preCheck`, which runs immediately
            # before `checkPhase` (`cargo test`) — after every
            # nativeBuildInput's setup hook has already run, so this
            # export is the last word.
            tests = craneLib.cargoTest (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                MICROKIT_SDK = mkSdk pkgs;
                # parser/foreign.rs's C reader embeds libclang (clang-sys's
                # `runtime` feature — no libclang needed to *build* fic,
                # only to run a test that actually reads a C header).
                # `clang-unwrapped` supplies both: `-print-resource-dir`
                # (so `<stdint.h>`/`<stdbool.h>` resolve — libclang, driven
                # directly rather than through the `clang` binary, doesn't
                # know where Clang's own bundled headers live otherwise)
                # and the libclang.so itself.
                nativeBuildInputs = commonArgs.nativeBuildInputs ++ [
                  pkgs.llvmPackages.clang-unwrapped
                ];
                preCheck = ''
                  export GCC="${pkgs.pkgsCross.aarch64-embedded.stdenv.cc}/bin/aarch64-none-elf-gcc"
                  export LD="${pkgs.pkgsCross.aarch64-embedded.stdenv.cc.bintools.bintools}/bin/aarch64-none-elf-ld"
                  export LIBCLANG_PATH="${pkgs.llvmPackages.libclang.lib}/lib"
                  echo "fic-test preCheck: GCC=$GCC LD=$LD LIBCLANG_PATH=$LIBCLANG_PATH"
                '';
              }
            );

            # `fire`'s tests. `tests` above runs plain `cargo test`, which at
            # this root selects the `fic` package only — so nothing in
            # `fire/` has ever run here. `-p fire` rather than `--workspace`:
            # the workspace also holds `fic-lsp`, which does not compile yet.
            #
            # Same toolchain provisioning as `tests` (fire/tests/build.rs
            # builds real images, and `fic` reads the demos' C headers
            # through libclang), plus the `fic` binary itself: `cargo test
            # -p fire` builds `fire` but not another package's binary, and
            # the build tests find `fic` beside `fire` in the target dir.
            fire-tests = craneLib.cargoTest (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                cargoTestExtraArgs = "-p fire";
                MICROKIT_SDK = mkSdk pkgs;
                nativeBuildInputs = commonArgs.nativeBuildInputs ++ [
                  pkgs.llvmPackages.clang-unwrapped
                ];
                preCheck = ''
                  export GCC="${pkgs.pkgsCross.aarch64-embedded.stdenv.cc}/bin/aarch64-none-elf-gcc"
                  export LD="${pkgs.pkgsCross.aarch64-embedded.stdenv.cc.bintools.bintools}/bin/aarch64-none-elf-ld"
                  export LIBCLANG_PATH="${pkgs.llvmPackages.libclang.lib}/lib"
                  cargoWithProfile build --locked --bin fic
                  echo "fire-test preCheck: GCC=$GCC LD=$LD LIBCLANG_PATH=$LIBCLANG_PATH"
                '';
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
                # parser/foreign.rs's C reader (#351): libclang, loaded lazily by
                # clang-sys's `runtime` feature, only when a project actually
                # imports a `.h`/`.c` file. `clang-unwrapped` supplies both
                # libclang.so and the `clang` binary its `-print-resource-dir`
                # shells out to, matched by construction.
                pkgs.llvmPackages.clang-unwrapped
              ];

            LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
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
