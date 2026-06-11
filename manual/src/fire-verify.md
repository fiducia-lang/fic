# Verifying: `fire verify`

`fire verify` checks a project's process-algebra model with the
[UPPAAL](https://uppaal.org/) model checker. It emits a UPPAAL XTA
model of the system (every PD's processes as timed automata, channels
as synchronisations), then runs `verifyta` and pretty-prints
per-query PASS / FAIL results.

> 🚧 The `verify` subcommand lands with
> [PR #174](https://github.com/fiducia-lang/fic/pull/174). On earlier
> versions the same behaviour is `fic <PROJECT_DIR> --verify`.

## Usage

```bash
fire verify [PROJECT_DIR] [-q <QUERY_FILE>]
```

| Argument / flag | Description |
|-----------------|-------------|
| `PROJECT_DIR` | Directory containing `project.toml`. Defaults to the current directory. |
| `-q, --query <QUERY_FILE>` | Override the query file. Resolution order: this flag > `[verify] query` in `project.toml` > the companion `.q` emitted alongside the model. |

## What it does

1. Reads `project.toml` and resolves the source directory.
2. Invokes `fic <src> --emit=xta`, writing `build/<name>.xml` (the
   UPPAAL model) and a companion `build/<name>.q` query file. The
   default queries are deadlock-freedom (`A[] not deadlock`) plus
   per-PD reachability and fairness properties.
3. Locates `verifyta` — `[verify] path` → `$VERIFYTA` → `PATH` — and
   runs it with `-t 0` (request a counterexample / witness trace),
   the model, the query file, and any `[verify] args`.
4. Parses the output and prints one PASS / FAIL line per query.
   Exits non-zero if any query fails.

## Reading the output

```console
$ fire verify demo/datadiode/
  ✓ Running verifyta: /opt/uppaal/bin/verifyta

  A[] not deadlock                          PASS
  E<> EthOuter.Handle_eth                   PASS
  ...
```

A failing query prints `FAIL` and, when verifyta produces one, the
counterexample trace:

```console
  A[] not deadlock                          FAIL
    Trace (12 steps):
      Phil0.Thinking → Phil0.HasLeft
      ...
      ↯ stuck at: Phil0.HasLeft, Phil1.HasLeft, ...
```

The `↯ stuck at` line lists each automaton's location in the deadlocked
state — usually enough to spot the circular wait. A `FAIL` on a
reachability query with *(property unreachable — no counterexample
trace)* means the named location can never be entered.

## Worked example: dining philosophers

The repository ships Hoare's dining philosophers (CSP §2.5) as two
fixtures — the canonical symmetric version, which deadlocks, and the
asymmetric "right-handed philosopher" fix, which does not:

```bash
fire verify tests/uppaal/philosophers            # A[] not deadlock → FAIL
fire verify tests/uppaal/philosophers-asymmetric # A[] not deadlock → PASS
```

Each fixture ships `expected.xml` / `expected.q` snapshots so you can
read a known-good UPPAAL model without running the tool.

## Custom queries

Write your own [UPPAAL query file](https://docs.uppaal.org/language-reference/requirements-specification/)
and pass it with `-q`:

```bash
fire verify demo/datadiode -q queries/liveness.q
```

Or pin it in the manifest so every `fire verify` uses it
(paths resolve relative to `project.toml`):

```toml
[verify]
mode  = "verifyta"
query = "queries/liveness.q"
```

## Relationship to the WF2 check

`fic` always runs **WF2**, a structural acyclicity check on the
channel dependency graph, before emitting a deployable image. WF2 is
an over-approximation: it rejects every cyclic topology, including
systems that are deadlock-free under a fair scheduler (the asymmetric
philosophers, for instance). When `fire verify` establishes
deadlock-freedom, you can build such systems anyway with
`fic --allow-wf2-cycles` — see the
[`fic` reference](fic-reference.md#--allow-wf2-cycles).
