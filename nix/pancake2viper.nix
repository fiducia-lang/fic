# pancake2viper (au-ts/pancake-transpiler): Pancake + its `/@ … @/` contracts
# → Viper, verified by Silicon. It embeds the JVM (jni) and also runs `cpp`,
# `cake` and `java` (Silicon) as subprocesses, so the wrapper sets everything
# it resolves at run time, CAKE_ML included: the cake it runs is always the
# revision whose `--explore` output it can parse.
{
  lib,
  stdenv,
  rustPlatform,
  fetchgit,
  fetchurl,
  makeWrapper,
  jdk21,
  viper-tools,
  # the transpiler's own `cake-toolchain` revision (2960)
  cake,
}:
let
  rev = "de3b5ad3e98627cd4b4645b454a26d4042626ef9";
  javaHome = jdk21.home;
  jvmLibs = lib.concatStringsSep ":" [
    "${javaHome}/lib"
    "${javaHome}/lib/server"
  ];
  libPathVar = if stdenv.hostPlatform.isDarwin then "DYLD_FALLBACK_LIBRARY_PATH" else "LD_LIBRARY_PATH";
in
rustPlatform.buildRustPackage {
  pname = "pancake2viper";
  version = "0-unstable-2026-05-14";
  src = fetchgit {
    url = "https://github.com/au-ts/pancake-transpiler.git";
    inherit rev;
    fetchSubmodules = true;
    hash = "sha256-GJqhpj1o14vHahshqa6TDlDbP3MXjlfHEvKIi8LgE94=";
  };
  cargoHash = "sha256-nX+9Eu6DdHyTUoIKyiBKjK1GmYT38R9feT998WGvHAQ=";
  cargoBuildFlags = [ "-p" "pancake2viper" ];
  # Upstream's tests need cake, Viper and z3 at test time; `fire`'s gated
  # test proves a real contract with this binary instead.
  doCheck = false;

  nativeBuildInputs = [ makeWrapper ];

  # viper-sys's build script generates the JNI bindings by reflecting on the
  # Viper jars in a JVM, and fetches asm.jar unless ASM_JAR names one.
  JAVA_HOME = javaHome;
  VIPER_HOME = "${viper-tools}/backends";
  ASM_JAR = fetchurl {
    url = "https://repo.maven.apache.org/maven2/asm/asm/3.3.1/asm-3.3.1.jar";
    hash = "sha256-wrOSdfjpUbx0dQCAoSZs2rw5OZvF4T1kK/LTRkSd9/M=";
  };
  preBuild = ''
    export ${libPathVar}=${jvmLibs}
  '';

  postPatch = ''
    pinned=$(tr -d '[:space:]' < cake-toolchain)
    if [ "$pinned" != ${toString cake.version} ]; then
      echo "pancake2viper pins cake $pinned, but this derivation runs cake ${toString cake.version}" >&2
      exit 1
    fi
  '';

  postInstall = ''
    wrapProgram $out/bin/pancake2viper \
      --set JAVA_HOME ${javaHome} \
      --set VIPER_HOME ${viper-tools}/backends \
      --set Z3_EXE ${viper-tools}/z3/bin/z3 \
      --set CAKE_ML ${lib.getExe cake} \
      --prefix ${libPathVar} : ${jvmLibs} \
      --prefix PATH : ${
        lib.makeBinPath [
          jdk21
          stdenv.cc
        ]
      }
  '';

  meta = {
    description = "Pancake to Viper transpiler and verifier";
    homepage = "https://github.com/au-ts/pancake-transpiler";
    mainProgram = "pancake2viper";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
      "aarch64-darwin"
    ];
  };
}
