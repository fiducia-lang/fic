# The fic-acsl Frama-C plugin (fic-acsl/): every function's ACSL contract as
# JSON on stdout, for fic's C reader. Built against nixpkgs' Frama-C, whose
# kernel and OCaml libraries findlib and dune-site find on OCAMLPATH; fic
# loads the result with `-load-module` (FIC_ACSL_PLUGIN), so no site install.
{
  lib,
  ocamlPackages,
  frama-c,
}:
ocamlPackages.buildDunePackage {
  pname = "frama-c-fic-acsl";
  version = "0.1.0";
  src = ../fic-acsl;

  buildInputs = [ frama-c ] ++ frama-c.buildInputs;
  preBuild = ''
    export OCAMLPATH=${frama-c}/lib''${OCAMLPATH:+:$OCAMLPATH}
  '';
  doCheck = false;

  meta = {
    description = "Frama-C plugin: each function's typed ACSL specification as JSON, for fic";
    inherit (frama-c.meta) platforms;
  };
}
