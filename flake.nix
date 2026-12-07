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
      # filib, linked into every PD, is built for this target.
      rustTargets = [ "aarch64-unknown-none" ];
      microkit-version = "2.3.0";
      # The supported systems, each with its own Microkit SDK release.
      sdks = {
        x86_64-linux = {
          platform = "linux-x86-64";
          hash = "sha256-95nmS3e2Y0Mu3SC5Yy7lMDabyhEw7vjgwGMJpXAz4Hs=";
        };
        aarch64-linux = {
          platform = "linux-aarch64";
          hash = "sha256-Chv1S0xxaf2ROQ4OcATLorQ9iaNaiXrCresl+AW0iBI=";
        };
        aarch64-darwin = {
          platform = "macos-aarch64";
          hash = "sha256-7WtFeEf/BbcpNLCKtsJDWcypYXHxAAEMElL+p4KsVXc=";
        };
      };
      mkSdk =
        pkgs:
        let
          sdk = sdks.${pkgs.stdenv.hostPlatform.system};
        in
        pkgs.fetchzip {
          url = "https://github.com/seL4/microkit/releases/download/${microkit-version}/microkit-sdk-${microkit-version}-${sdk.platform}.tar.gz";
          inherit (sdk) hash;
        };
    in
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = builtins.attrNames sdks;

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
          # Fiducia sources.
          fiFileFilter = path: _type: builtins.match ".*fi$" path != null;
          fisFileFilter = path: _type: builtins.match ".*fis$" path != null;
          # UPPAAL artefacts: the `--emit=xta` snapshot fixtures, the
          # hand-written reference models of the echo-server playground,
          # and the query files.
          xtaFileFilter = path: _type: builtins.match ".*\\.xta$" path != null;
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
          # The Viper model of a ring worked by Pancake (`filib/pnk/ring.vpr`),
          # embedded in fic and fire.
          vprFileFilter = path: _type: builtins.match ".*\\.vpr$" path != null;

          fiduciaOrCargo =
            path: type:
            (fiFileFilter path type)
            || (fisFileFilter path type)
            || (xtaFileFilter path type)
            || (xmlFileFilter path type)
            || (qFileFilter path type)
            || (cFileFilter path type)
            || (hFileFilter path type)
            || (pnkFileFilter path type)
            || (vprFileFilter path type)
            || (craneLib.filterCargoSources path type);

          # The Pancake toolchain. Two CakeML revisions: 3440 builds images
          # (2960's export entry clobbers callee-saved x19–x24/x29), 2960 is
          # the only one pancake2viper can read (3440's `--explore` output
          # parses to an empty program).
          cake-3440 = pkgs.callPackage ./nix/cakeml.nix {
            rev = 3440;
            hashes = {
              cake-x64-64 = "sha256-BrzsuD3uBkNrLJRMU2rOl9t5qZsKxb6yA3H7CHMN4H8=";
              cake-arm8-64 = "sha256-6/rXxZ/BC6JBliAXXz1seJe5ZIlX0bh6uz3tDnch77o=";
            };
          };
          cake-2960 = pkgs.callPackage ./nix/cakeml.nix {
            rev = 2960;
            hashes = {
              cake-x64-64 = "sha256-QwqMhdIBNe5AJC0RuLRP48EBz3MSIBBDRERNNKZxWqw=";
              cake-arm8-64 = "sha256-FVW9iWI/OQvG9gur0H+v93h0Ddz2RGEgaMXX/whqINA=";
            };
          };
          viper-tools = pkgs.callPackage ./nix/viper-tools.nix { };
          pancake2viper = pkgs.callPackage ./nix/pancake2viper.nix {
            inherit viper-tools;
            cake = cake-2960;
          };
          # What `fire build` / `fire verify` read for a Pancake project, for
          # the dev shell and `fire-tests` alike. verifyta stays the user's.
          pancakeEnv = {
            CAKE_ML = lib.getExe cake-3440;
            PANCAKE2VIPER_CAKE = lib.getExe cake-2960;
            PANCAKE2VIPER = lib.getExe pancake2viper;
            VIPER_HOME = "${viper-tools}/backends";
            Z3_EXE = "${viper-tools}/z3/bin/z3";
          };
          # Frama-C, for a project whose C carries ACSL: fic reads the contracts
          # through the fic-acsl plugin, `fire verify` proves them with WP.
          # nixpkgs' default build, which the binary cache serves. Frama-C
          # preprocesses with `$CPP`; the host compiler is `cc` everywhere,
          # `gcc` only on Linux.
          frama-c = pkgs.frama-c;
          fic-acsl = pkgs.callPackage ./nix/fic-acsl.nix { inherit frama-c; };
          # WP's SMT prover, for the goals its own simplifier (Qed) leaves, a
          # loop invariant say: `-wp-prover z3`. WP reaches a prover through
          # why3, which reads where it is from this file.
          why3-conf = pkgs.runCommand "why3.conf" {
            nativeBuildInputs = [
              pkgs.why3
              pkgs.z3
            ];
          } "HOME=$TMPDIR why3 config detect -C $out";
          framacEnv = {
            FRAMAC = lib.getExe frama-c;
            WHY3CONFIG = "${why3-conf}";
            # Where buildDunePackage installs the module fic loads with
            # `-load-module`.
            FIC_ACSL_PLUGIN = "${fic-acsl}/lib/ocaml/${pkgs.ocamlPackages.ocaml.version}/site-lib/frama-c-fic-acsl/core/fic_acsl.cmxs";
            CPP = "${pkgs.stdenv.cc}/bin/cc -E -C -I.";
          };
          # The host C and C++ compilers for build scripts: cc-rs reads
          # HOST_CC/HOST_CXX before CC/CXX, which the cross cc-wrapper sets to
          # its aarch64-none-elf tools.
          hostCcEnv = {
            HOST_CC = "${pkgs.stdenv.cc}/bin/cc";
            HOST_CXX = "${pkgs.stdenv.cc}/bin/c++";
          };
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
            }
            // hostCcEnv;
          };

          # Build the executable package.
          packages.cake-3440 = cake-3440;
          packages.cake-2960 = cake-2960;
          packages.viper-tools = viper-tools;
          packages.pancake2viper = pancake2viper;
          packages.frama-c = frama-c;
          packages.fic-acsl = fic-acsl;

          packages.default = craneLib.buildPackage {
            src = lib.cleanSourceWith {
              src = ./.; # The original, unfiltered source
              filter = fiduciaOrCargo;
              name = "source"; # Be reproducible, regardless of the directory name
            };
            MICROKIT_SDK = mkSdk pkgs;

            cargoArtifacts = craneLib.buildDepsOnly commonArgs;
            # The tests run in `checks.tests`, which has libclang for
            # foreign/c.rs's C reader; crane's own check phase here would
            # run them again without it.
            doCheck = false;
          };
          checks = {
            # Include the final binary build so `nix flake check` is complete.
            inherit (config.packages) default;
            # The Frama-C plugin compiles against the Frama-C the shell provides.
            inherit fic-acsl;

            clippy = craneLib.cargoClippy (
              commonArgs
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                # Both shipped packages, tests and benches included.
                cargoExtraArgs = "--locked -p fic -p fire -p benchmark";
                cargoClippyExtraArgs = "--all-targets -- -D warnings";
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
            # GCC/LD are set in `preCheck`, not as derivation attributes: the
            # native toolchain's cc-wrapper setup hook exports its own `LD`
            # after the attributes are set, and `preCheck` runs after every
            # setup hook.
            # With `framacEnv`, the test that drives Frama-C and the plugin runs
            # instead of skipping.
            tests = craneLib.cargoTest (
              commonArgs
              // framacEnv
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                MICROKIT_SDK = mkSdk pkgs;
                # foreign/c.rs's C reader loads libclang at run time, only
                # for a test that reads a C header. `clang-unwrapped` gives
                # both libclang.so and `-print-resource-dir`, where Clang's
                # bundled headers (`<stdint.h>`) live.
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

            # `fire`'s and `benchmark`'s tests: `tests` above covers only the `fic` package, and
            # `--workspace` would take in `fic-lsp`, which Release checks.
            # Same provisioning as `tests`, plus the `fic` binary, which
            # `cargo test -p fire` does not build and the build tests look
            # for beside `fire`.
            # With `pancakeEnv`, the Pancake image build and the contract proof
            # run instead of skipping.
            fire-tests = craneLib.cargoTest (
              commonArgs
              // pancakeEnv
              // framacEnv
              // {
                cargoArtifacts = craneLib.buildDepsOnly commonArgs;
                cargoTestExtraArgs = "-p fire -p benchmark";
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
          devShells.default = craneLib.devShell (
            {
            packages =
              (commonArgs.nativeBuildInputs or [ ])
              ++ (commonArgs.buildInputs or [ ])
              ++ [
                pkgs.rust-analyzer-unwrapped
                pkgs.scc # SLOC counting, in benchmark.yml
                # foreign/c.rs's C reader: libclang, loaded only when a
                # project imports a `.h`/`.c` file. `clang-unwrapped` supplies
                # libclang.so and the matching `clang` for its
                # `-print-resource-dir`.
                pkgs.llvmPackages.clang-unwrapped
              ];

            LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
            RUST_SRC_PATH = "${
              pkgs.rust-bin.${rustChannel}.${rustVersion}.rust-src
            }/lib/rustlib/src/rust/library";
            MICROKIT_SDK = mkSdk pkgs;
            # The image build's cross toolchain, by the names fic reads.
            GCC = "${pkgs.pkgsCross.aarch64-embedded.stdenv.cc}/bin/aarch64-none-elf-gcc";
            LD = "${pkgs.pkgsCross.aarch64-embedded.stdenv.cc.bintools.bintools}/bin/aarch64-none-elf-ld";
          }
            // pancakeEnv
            // framacEnv
            // hostCcEnv
          );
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
