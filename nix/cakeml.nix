# The CakeML compiler at one regression revision: the bootstrapped compiler's
# assembly (cake.S) linked with its FFI, as the artefact's own Makefile does.
{
  lib,
  stdenv,
  fetchurl,
  rev,
  # artefact name → sha256 of its tarball
  hashes,
}:
let
  artefact = if stdenv.hostPlatform.isAarch64 then "cake-arm8-64" else "cake-x64-64";
in
stdenv.mkDerivation {
  pname = "cakeml";
  version = toString rev;
  src = fetchurl {
    url = "https://cakeml.org/regression/artefacts/${toString rev}/${artefact}.tar.gz";
    hash = hashes.${artefact};
  };
  # cake.S is position-dependent.
  hardeningDisable = lib.optionals stdenv.hostPlatform.isLinux [ "pie" ];
  buildPhase = ''
    runHook preBuild
    make cake
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    install -Dm755 cake $out/bin/cake
    runHook postInstall
  '';
  meta = {
    description = "The CakeML compiler (regression revision ${toString rev})";
    homepage = "https://cakeml.org";
    mainProgram = "cake";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
      "aarch64-darwin"
    ];
  };
}
