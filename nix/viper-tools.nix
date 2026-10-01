# ViperTools, as viper-ide releases it: the Viper backends (the jars Silicon
# runs from) and the z3 they were released with. Boogie (Carbon's backend)
# is left out — nothing here uses Carbon.
{
  lib,
  stdenv,
  fetchzip,
  autoPatchelfHook,
  z3,
}:
let
  version = "4.3.1";
  # aarch64-linux has no release of its own: the Linux zip's jars run on any
  # JVM, but its z3 is x86_64, so nixpkgs' z3 stands in (a newer z3 than
  # Silicon was released with).
  zips = {
    x86_64-linux = {
      name = "ViperToolsLinux";
      hash = "sha256-/YlzMkucy96eI8bFLYgVQjqsY2ZmO/lWaihdwaz2fz4=";
    };
    aarch64-linux = zips.x86_64-linux;
    aarch64-darwin = {
      name = "ViperToolsMacARM";
      hash = "sha256-V/HJGBDpaSSsqA7eoBkU1fUa3tEtmNsCfZ+jQIm8EUQ=";
    };
  };
  zip = zips.${stdenv.hostPlatform.system};
  bundledZ3 = stdenv.hostPlatform.system != "aarch64-linux";
in
stdenv.mkDerivation {
  pname = "viper-tools";
  inherit version;
  src = fetchzip {
    url = "https://github.com/viperproject/viper-ide/releases/download/v${version}/${zip.name}.zip";
    inherit (zip) hash;
    stripRoot = false;
  };
  nativeBuildInputs = lib.optionals (stdenv.hostPlatform.isLinux && bundledZ3) [ autoPatchelfHook ];
  buildInputs = lib.optionals (stdenv.hostPlatform.isLinux && bundledZ3) [ stdenv.cc.cc.lib ];
  dontBuild = true;
  installPhase = ''
    runHook preInstall
    mkdir -p $out
    cp -r backends $out/
  ''
  + (
    if bundledZ3 then
      ''
        cp -r z3 $out/
        chmod +x $out/z3/bin/z3
      ''
    else
      ''
        mkdir -p $out/z3/bin
        ln -s ${lib.getExe z3} $out/z3/bin/z3
      ''
  )
  + ''
    runHook postInstall
  '';
  meta = {
    description = "Viper verification backends with their z3";
    homepage = "https://www.pm.inf.ethz.ch/research/viper.html";
    platforms = builtins.attrNames zips;
  };
}
