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

## Verifying the deadlock with UPPAAL

```bash
cargo run -- demo/philosophers --emit=uppaal -o demo/philosophers/philosophers.xml
verifyta demo/philosophers/philosophers.xml demo/philosophers/philosophers.q
# Expected: Property is NOT satisfied for `A[] not deadlock`,
# with a counter-example trace exhibiting the circular wait.
```

The `--emit=uppaal` flag writes the timed-automata model (`.xml`) and a
companion query file (`.q`) containing `A[] not deadlock`. UPPAAL's
`verifyta` confirms the textbook deadlock by exhibiting a counter-example.

## The fix

`demo/philosophers-asymmetric/` carries Hoare's deadlock-free variant
(§2.5.4: phil5 picks RIGHT first), where `A[] not deadlock` is satisfied.

## Files

| File | Role |
|---|---|
| `philosophers.fis` | 12 PDs (6 phil + 6 fork) and 12 channels. |
| `phil{0..5}.fi` | per-philosopher `Process Phil()` body, all symmetric. |
| `fork{0..5}.fi` | per-fork external choice between two adjacent philosophers. |
