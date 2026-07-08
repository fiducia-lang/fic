# datadiode: fic-generated vs hand-written baseline

_Sample report, generated 2026-07-08 on an Apple M-series host by experiments/datadiode/run.sh._

## Conformance

fic: host-driven, 4 frames forwarded across the diode this run. baseline: self-generated, {'FORWARD': 2, 'PING': 6, 'DATA': 2} class mix.

### fic-generated (virtio, host-driven)
- PASS — every staged forward crossed the diode: pass+drop = forward (4+0/4)
- PASS — every diode pass delivered inner-side (4/4)
- PASS — length preserved forward → pass → deliver (per frame, in order)
- PASS — diode invariant (log): every pass flows o2d → d2i
- PASS — host-observed: forwarded frames arrive inner-side, no inner→outer leak (PASS)

### hand-written baseline
- PASS — every FORWARD delivered inner-side or explicitly dropped (2+0+0/2)
- PASS — outer transmissions = PING replies + DATA sends (8/6+2)
- PASS — diode invariant: no inner → outer pass events

## Performance (QEMU, indicative)

fic per-frame diode traversal (cntpct ticks; stage deltas in ticks):

| # | forward→deliver | →pass | →deliver |
|---|---|---|---|
| 1 | 74375 (1190 µs) | 41000 | 33375 |
| 2 | 26188 (419 µs) | 11500 | 14688 |
| 3 | 24625 (394 µs) | 13250 | 11375 |
| 4 | 23125 (370 µs) | 11750 | 11375 |

diode traversal forward→deliver: min 370 µs, median 419 µs, max 1190 µs over 4 forwarded frames

baseline: inner-side send-to-send spacing: min 4410886 µs, max 4410886 µs over 1 gaps (the baseline logs no inject-side timestamps, so end-to-end latency is not measurable there)

## Code size

| bucket | SLOC |
|---|---|
| fic: model (.fis + .fi) | 110 |
| fic: hand-written drivers (.c/.h) | 685 |
| **fic: total hand-authored** | **795** |
| fic: generated C (build/gen) | 373 |
| baseline: hand-written C (.c/.h) | 1261 |
| baseline: hand-written SDF (.system) | 91 |
| **baseline: total hand-authored** | **1352** |

Per-PD ELF sizes (bytes):

| side | PD | text | data | bss |
|---|---|---|---|---|
| fic | eth_outer | 13149 | 56 | 4456 |
| fic | dd | 6593 | 56 | 216 |
| fic | eth_inner | 12653 | 56 | 4456 |
| baseline | eth | 15891 | 40 | 2312 |
| baseline | ddiode | 6326 | 16 | 152 |
| baseline | simulate | 12611 | 56 | 200 |

(baseline's `eth.elf` serves both eth PDs; fic emits one ELF per PD.)

Image size: fic 2719888 bytes · baseline 2740520 bytes

## Build time (clean)

- fic end-to-end (parse → passes → codegen → cross-compile → pack): 678 ms
- baseline (`make clean && make build`): 210 ms

Scope parity: both timings end at a bootable image — the baseline's figure includes its Microkit-tool run (hand-written `.system` → image, ~5 ms), fic's includes the equivalent in-process packing *plus* the model front-end and C generation (sub-millisecond in release — see the criterion benches). The remaining gap is compilation fan-out, not the fic compiler: fic compiles each driver TU once per importing PD and links one ELF per PD, while `make` shares objects and reuses `eth.elf` for both eth PDs. Per-invocation gcc/ld cost is the same on both sides; opt-in object sharing (#247) would close most of the gap.

## Caveats

- The fic side is driven by real host traffic over virtio (deterministic); the baseline self-generates from a seeded PRNG, so the two runs are compared by per-side invariants, not trace-identically.
- QEMU timing is indicative, not hardware-representative.
- The baseline logs no inject-side timestamps; the comparable span is fic's forward→deliver diode traversal.
