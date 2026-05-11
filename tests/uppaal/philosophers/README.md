# Dining Philosophers — symmetric (deadlocked)

Six philosophers, six forks. Hoare's canonical CSP example
(*Communicating Sequential Processes*, §2.5) — and the textbook
demonstration that *symmetric* policies for shared-resource
acquisition deadlock under interleaving.

```text
PHIL(i) = think -> picks(left)  -> picks(right)
       -> eat   -> puts(right) -> puts(left)
       -> PHIL(i)
```

All six philosophers are identical: each picks LEFT first, then RIGHT.
The deadlock cycle is reachable when every philosopher simultaneously
holds its left fork and waits for the right.

This directory is the canonical fixture for the `--emit=uppaal`
integration test (`tests/uppaal_emit.rs`); the `expected.xml` and
`expected.q` snapshots are committed alongside the source so reviewers
can read the generated model without running the tool.

## Verifying the deadlock with UPPAAL

```bash
cargo run -- tests/uppaal/philosophers --emit=uppaal \
    -o tests/uppaal/philosophers/out.xml
verifyta tests/uppaal/philosophers/out.xml \
         tests/uppaal/philosophers/out.q
# Expected: Property is NOT satisfied for `A[] not deadlock`,
# with a counter-example trace exhibiting the circular wait.
```

The `--emit=uppaal` flag writes the timed-automata model (`.xml`) and a
companion query file (`.q`) containing `A[] not deadlock` plus per-PD
reachability and fairness queries. UPPAAL's `verifyta` confirms the
textbook deadlock by exhibiting a counter-example.

## The fix

`tests/uppaal/philosophers-asymmetric/` carries Hoare's deadlock-free
variant (§2.5.4: phil5 picks RIGHT first), where `A[] not deadlock` is
satisfied.

## Files

| File | Role |
|---|---|
| `philosophers.fis` | 12 PDs (6 phil + 6 fork) and 12 channels. |
| `phil{0..5}.fi` | per-philosopher `Process Phil()` body, all symmetric. |
| `fork{0..5}.fi` | per-fork external choice between two adjacent philosophers. |
| `expected.xml` | committed UPPAAL NTA snapshot (regression baseline). |
| `expected.q` | committed query file snapshot — deadlock + reachability + fairness. |
