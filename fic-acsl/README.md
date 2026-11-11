# fic-acsl — Frama-C plugin for fic

Frama-C parses and types ACSL. This plugin writes the result — each
function's specification as the `Cil_types` logic AST — as one JSON object
on stdout, so `fic` reads Frama-C's parsed object rather than re-parsing
re-printed text. The plugin decides nothing: every node is written under its
`Cil_types` constructor name, and a node fic does not model is written with
its pretty-printed text so fic can name it in a diagnostic. Lowering to fic's
contract IR is `src/foreign/c/acsl.rs`'s.

```sh
frama-c -quiet -no-unicode -fic-acsl-json -cpp-extra-args=-I<dir> file.c
```

prints one line of JSON as its last output. Without `-fic-acsl-json` the
plugin does nothing, so an installed plugin is inert in `fire verify`'s
`frama-c -wp` run.

Each function in the JSON has two fields that `fire verify` reads:
`defined`, true when the function's body is in the file, and `file`, the
file that declares it. `fire verify` uses them to list the contracts on
functions that have no body in the project.

## Build and install

Written against **Frama-C 33** (Arsenic), the version `nix/fic-acsl.nix` builds it
against — `nix develop` provides Frama-C, the built plugin and `FRAMAC` /
`FIC_ACSL_PLUGIN`, so under nix there is nothing to install. By hand, the opam
install of Frama-C 33 provides the development libraries and `dune`
(`opam install frama-c.33.0`); 32 differs in one constructor (`Tif`'s condition).

```sh
cd fic-acsl
dune build @install
dune install            # into Frama-C's plugins site: auto-loaded by every frama-c
```

Without installing, point fic at the built module instead:

```sh
export FIC_ACSL_PLUGIN=$PWD/_build/install/default/lib/frama-c/plugins/fic-acsl/fic_acsl.cmxs
```

fic then passes `-load-module $FIC_ACSL_PLUGIN`.

## JSON shape

```json
{"functions": [
  {"name": "tally", "params": ["r"],
   "behaviors": [
     {"name": "default!",
      "requires": [
        {"text": "0 <= r < 5",
         "pred": {"node": "Pand",
                  "lhs": {"node": "Prel", "rel": "Rle", "lhs": {"node": "TConst", "const": {"kind": "Integer", "value": "0"}},
                                                        "rhs": {"node": "TCast", "implicit": true, "term": {"node": "TLval", "host": {"kind": "TVar", "name": "r"}, "offset": false}}},
                  "rhs": {"node": "Prel", "rel": "Rlt", "lhs": {"node": "TCast", "implicit": true, "term": {"node": "TLval", "host": {"kind": "TVar", "name": "r"}, "offset": false}},
                                                        "rhs": {"node": "TConst", "const": {"kind": "Integer", "value": "5"}}}}}],
      "ensures":  [{"kind": "Normal", "text": "\\result == \\old(r) + 1", "pred": PRED}],
      "assigns":  []}]}]}
```

`pred` is the typed tree, which is what fic reads. `text` is Frama-C's own
pretty-print of that same tree, which fic's diagnostics quote so a clause
it cannot lower is named as it was written; note that the printer re-chains
a conjunction of comparisons, so the text says `0 <= r < 5` while the tree
is the `Pand` of two `Prel`s. Frama-C has
also expanded the macro (`N` → `5`), wrapped each C `int` in an implicit
cast to a logic integer, and inserted `\old` where an `ensures` names a
parameter.

`assigns` is `"any"` when the clause is absent, else a list of
`{"text", "term"}` (empty for `assigns \nothing;`). Only the user-written
specification is exported (`Emitter.end_user`), never one Frama-C generated.

`PRED` and `TERM` are objects whose first field is `"node"`, the `Cil_types`
constructor:

| Node | Fields |
|---|---|
| `Ptrue`, `Pfalse` | |
| `Prel` | `rel` (`Rlt Rgt Rle Rge Req Rneq`), `lhs`, `rhs` (terms) |
| `Pand`, `Por`, `Pxor`, `Pimplies`, `Piff` | `lhs`, `rhs` (preds) |
| `Pnot` | `pred` |
| `Pif` | `cond` (a predicate — Frama-C 33), `then`, `else` (preds) |
| `Pat` | `label` (`Old Here Pre Post …`), `pred` |
| `TConst` | `const`: `{"kind": "Integer", "value": "5"}`, `{"kind": "Boolean", "value": true}`, … |
| `TLval` | `host`: `{"kind": "TVar", "name"}`, `{"kind": "TResult"}`, `{"kind": "TMem", "term"}`; `offset`: true when a field/index offset follows |
| `TUnOp` | `op` (`Neg BNot LNot`), `term` |
| `TBinOp` | `op` (`PlusA MinusA Mult Div Mod Lt Gt Le Ge Eq Ne LAnd LOr …`), `lhs`, `rhs` |
| `Tif` | `cond` (a predicate — Frama-C 33), `then`, `else` (terms) |
| `Tat` | `label`, `term` |
| `TCast` | `implicit` (true for Frama-C's own int→integer promotion), `term` |
| anything else | `text`: the pretty-printed node |
