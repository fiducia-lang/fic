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

## Build and install

Needs the Frama-C development libraries and `dune` — the opam install of
Frama-C provides both (`opam install frama-c`).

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
      "requires": [{"text": "0 <= r < 5", "pred": PRED}],
      "ensures":  [{"kind": "Normal", "text": "\\result == \\old(r) + 1", "pred": PRED}],
      "assigns":  "any"}]}]}
```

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
| `Pif` | `cond` (term), `then`, `else` (preds) |
| `Pat` | `label` (`Old Here Pre Post …`), `pred` |
| `TConst` | `const`: `{"kind": "Integer", "value": "5"}`, `{"kind": "Boolean", "value": true}`, … |
| `TLval` | `host`: `{"kind": "TVar", "name"}`, `{"kind": "TResult"}`, `{"kind": "TMem", "term"}`; `offset`: true when a field/index offset follows |
| `TUnOp` | `op` (`Neg BNot LNot`), `term` |
| `TBinOp` | `op` (`PlusA MinusA Mult Div Mod Lt Gt Le Ge Eq Ne LAnd LOr …`), `lhs`, `rhs` |
| `Tif` | `cond`, `then`, `else` |
| `Tat` | `label`, `term` |
| `TCast` | `implicit` (true for Frama-C's own int→integer promotion), `term` |
| anything else | `text`: the pretty-printed node |
