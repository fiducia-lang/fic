# Verifying: `fire verify`

`fire verify` checks the UPPAAL model `fire build` wrote against the
project's queries, with UPPAAL's `verifyta`. The model assumes the
contracts of the imported code, so it proves those first. It never
writes the model: run `fire build` first, and again after a source
changes.

## Usage

```bash
fire verify [PROJECT_DIR] [-q <QUERY_FILE>] [-o <OUTPUT_FILE>]
```

| Argument / flag | Description |
|-----------------|-------------|
| `PROJECT_DIR` | The directory holding `fire.toml`. Defaults to the current directory. |
| `-q, --query <QUERY_FILE>` | One query file, instead of every `.q` in `<src>/spec/`. |
| `-o, --output <OUTPUT_FILE>` | Also save the report as plain text, even when the run fails. |

## What it does

1. Reads `fire.toml` and resolves the source directory.
2. Proves the imported code's contracts with the
   [code verifier](fire-toml.md#verifycode_verifier--code-verifiers)
   for each language that has any: Frama-C for annotated C, `pancake2viper`
   for Pancake. Files without contracts have nothing to prove.
3. Reads `build/<name>.xta`. The `--pretty` XML is for the GUI only.
4. Runs `verifyta` (`[verify.model_checker] path`, then `$VERIFYTA`, then
   `PATH`) on the model and each query file, asking for a trace.
5. Prints one PASS / FAIL line per query, and exits non-zero if any
   check fails, or if `verifyta` answered fewer queries than a file holds
   (a refused licence, a crash).

## Writing queries

Which properties matter depends on the application, so `fic` emits only
the model and you write the queries: a
[UPPAAL query file](https://docs.uppaal.org/language-reference/requirements-specification/)
in `<src>/spec/`, part of the project's sources.

Queries name the process *instances* of the model (the PD names) and
their locations; a PD's variables keep their names, and a struct's field
is `pd.var.field`. Read `build/<name>.xta`, or open the `--pretty` XML in
the UPPAAL GUI, to find them.

## Worked example: ping-pong

`demo/pingpong/` has two PDs, `ping` and `pong`, which bounce a
notification `ROUNDS` times over a cyclic channel (`ping <-> pong`) and
then stop. WF2 would reject the cycle, so the manifest sets
`allow_wf2_cycles` and `spec/pingpong.q` decides deadlock freedom
instead:

```console
$ fire verify demo/pingpong/
fire: verifying pingpong
  ✓ Running frama-c: /usr/local/bin/frama-c

  ACSL: pingpong.c                                         PASS
  ✓ Running verifyta: /opt/uppaal/bin/verifyta
  ✓ Query file: demo/pingpong/spec/pingpong.q

  Q1  A[] (deadlock imply ping.rounds == ROUNDS)           PASS
  Q2  E<> ping.rounds == ROUNDS                            PASS
  Q3  A[] ping.rounds <= ROUNDS                            PASS
  Q4  E<> pong.L2                                          PASS
  Q5  A<> ping.rounds == ROUNDS                            PASS
```

Q1 is deadlock freedom up to the intended end: the finished rally is a
state where both PDs wait, so a plain `A[] not deadlock` would fail on it.
Q5 says the rally finishes on every path.

## Reading a failure

A failing query prints `FAIL` and, when `verifyta` produces one, the
trace:

```console
  Q1  A[] not deadlock                                     FAIL
    Trace (12 steps):
      ...
      ↯ stuck at: ping.L1, pong.L2
```

The `↯ stuck at` line gives each automaton's location in the deadlocked
state, usually enough to spot the circular wait. A reachability query
that fails with *(property unreachable — no counterexample trace)* names
a state that can never be entered.
