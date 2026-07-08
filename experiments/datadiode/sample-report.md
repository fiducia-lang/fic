# datadiode: fic-generated vs hand-written baseline

_Sample report, generated 2026-07-08 on an Apple M-series host by experiments/datadiode/run.sh._

## Conformance

Traffic mix (10 seeded injections each; independent seeds): fic {'FORWARD': 4, 'PING': 2, 'DATA': 4} · baseline {'FORWARD': 2, 'PING': 6, 'DATA': 2}

### fic-generated
- PASS — every FORWARD staged into o2d (4/4)
- PASS — diode pass+drop accounts for every forward (4+0/4)
- PASS — every pass delivered and transmitted inner-side (4/4/4)
- PASS — length preserved forward → pass → deliver (per frame, in order)
- PASS — outer transmissions = PING replies + DATA sends (6/2+4)
- PASS — diode invariant: every pass flows o2d → d2i, none reverse

### hand-written baseline
- PASS — every FORWARD delivered inner-side or explicitly dropped (2+0+0/2)
- PASS — outer transmissions = PING replies + DATA sends (8/6+2)
- PASS — diode invariant: no inner → outer pass events

## Performance (QEMU, indicative)

fic per-FORWARD latency (cntpct ticks; stage deltas in ticks):

| # | inject→deliver | →forward | →pass | →deliver |
|---|---|---|---|---|
| 1 | 89688 (1435 µs) | 45250 | 25438 | 19000 |
| 2 | 34813 (557 µs) | 15813 | 9312 | 9688 |
| 3 | 36750 (588 µs) | 17375 | 9000 | 10375 |
| 4 | 35000 (560 µs) | 17125 | 8813 | 9062 |

end-to-end inject→deliver: min 557 µs, median 588 µs, max 1435 µs over 4 FORWARD frames

baseline: inner-side send-to-send spacing: min 5421849 µs, max 5421849 µs over 1 gaps (the baseline logs no inject-side timestamps, so end-to-end latency is not measurable there)

## Code size

| bucket | SLOC |
|---|---|
| fic: model (.fis + .fi) | 175 |
| fic: hand-written drivers (.c/.h) | 758 |
| **fic: total hand-authored** | **933** |
| fic: generated C (build/gen) | 554 |
| baseline: hand-written C (.c/.h) | 1261 |
| baseline: hand-written SDF (.system) | 91 |
| **baseline: total hand-authored** | **1352** |

Per-PD ELF sizes (bytes):

| side | PD | text | data | bss |
|---|---|---|---|---|
| fic | eth_outer | 12369 | 64 | 2520 |
| fic | dd | 6593 | 56 | 216 |
| fic | eth_inner | 11473 | 64 | 2520 |
| fic | simulate | 8225 | 16 | 216 |
| baseline | eth | 15891 | 40 | 2312 |
| baseline | ddiode | 6326 | 16 | 152 |
| baseline | simulate | 12611 | 56 | 200 |

(baseline's `eth.elf` serves both eth PDs; fic emits one ELF per PD.)

Image size: fic 2732128 bytes · baseline 2740520 bytes

## Build time (clean)

- fic end-to-end (parse → passes → codegen → cross-compile → pack): 643 ms
- baseline (`make clean && make build`): 220 ms

Scope parity: both timings end at a bootable image — the baseline's figure includes its Microkit-tool run (hand-written `.system` → image, ~5 ms), fic's includes the equivalent in-process packing *plus* the model front-end and C generation (sub-millisecond in release — see the criterion benches). The remaining gap is compilation fan-out, not the fic compiler: fic compiles each driver TU once per importing PD and links one ELF per PD (17 compiles + 4 links here), while make shares objects and reuses `eth.elf` for both eth PDs (5 compiles + 3 links). Per-invocation gcc/ld cost is the same on both sides; object sharing in fic's compile step would close most of the gap.

## Caveats

- Seeds differ (the baseline perturbs its PRNG seed with a link address), so conformance is per-side invariants plus the mix table — not trace-identical runs.
- QEMU timing is indicative, not hardware-representative.
- The baseline logs no inject-side timestamps; end-to-end latency is fic-only.
