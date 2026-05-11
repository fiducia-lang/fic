# Dining Philosophers — asymmetric (deadlock-free)

Hoare's deadlock-free variant of the dining philosophers
(*Communicating Sequential Processes*, §2.5.4): one of the philosophers
is *right-handed*. By inverting phil5 alone, the circular-wait cycle
is broken; the system is provably deadlock-free.

```text
PHIL(i)  = think -> picks(left)  -> picks(right)
        -> eat   -> puts(right) -> puts(left)  -> PHIL(i)             // i ∈ 0..4
PHIL(5)  = think -> picks(right) -> picks(left)
        -> eat   -> puts(left)  -> puts(right) -> PHIL(5)
```

The model and channel layout are otherwise identical to
`tests/uppaal/philosophers/`; only `phil5.fi` differs.

## Verifying deadlock-freedom with UPPAAL

```bash
cargo run -- tests/uppaal/philosophers-asymmetric --emit=uppaal \
    -o tests/uppaal/philosophers-asymmetric/out.xml
verifyta tests/uppaal/philosophers-asymmetric/out.xml \
         tests/uppaal/philosophers-asymmetric/out.q
# Expected: Property is satisfied for `A[] not deadlock`.
```

## See also

`tests/uppaal/philosophers/` carries the symmetric variant whose
deadlock `verifyta` will exhibit as a counter-example trace.

## Files

| File | Role |
|---|---|
| `philosophers.fis` | 12 PDs (6 phil + 6 fork) and 12 channels. |
| `phil{0..4}.fi` | symmetric philosophers — pick LEFT then RIGHT. |
| `phil5.fi` | the right-handed philosopher — picks RIGHT then LEFT. |
| `fork{0..5}.fi` | per-fork external choice between two adjacent philosophers. |
| `expected.xml` | committed UPPAAL NTA snapshot (regression baseline). |
| `expected.q` | committed query file snapshot — deadlock + reachability + fairness. |
