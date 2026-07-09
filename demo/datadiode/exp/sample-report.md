# datadiode: fic-generated vs hand-written baseline

_Sample report, generated 2026-07-09 on an Apple M-series host by demo/datadiode/exp/run.sh._

## Conformance

Both sides are now driven by the same host traffic over virtio (data-diode#4): fic forwarded 4 frames, baseline 4, this run.

### fic-generated (virtio, host-driven)
- PASS — every staged forward crossed the diode: pass+drop = forward (4+0/4)
- PASS — every diode pass delivered inner-side (4/4)
- PASS — length preserved forward → pass → deliver (per frame, in order)
- PASS — diode invariant (log): every pass flows o2d → d2i
- PASS — host-observed: forwarded frames arrive inner-side, no inner→outer leak (PASS)

### hand-written baseline (virtio, host-driven)
- PASS — every forwarded frame delivered inner-side or dropped (4+0/4)
- PASS — host-observed: forwarded frames arrive inner-side, no inner→outer leak (PASS)

## Performance (QEMU, indicative)

fic per-frame diode traversal (cntpct ticks; stage deltas in ticks):

| # | forward→deliver | →pass | →deliver |
|---|---|---|---|
| 1 | 62125 (994 µs) | 33188 | 28937 |
| 2 | 21000 (336 µs) | 10812 | 10188 |
| 3 | 20375 (326 µs) | 10375 | 10000 |
| 4 | 18937 (303 µs) | 8937 | 10000 |

diode traversal forward→deliver: min 303 µs, median 336 µs, max 994 µs over 4 forwarded frames

baseline: 4 forwarded / 4 delivered. The baseline emits no per-stage timestamps, so its diode-traversal latency is not measured; the fic-side figures above characterise the generated pipeline.

## Code size

| bucket | SLOC |
|---|---|
| fic: model (.fis + .fi) | 108 |
| fic: hand-written drivers (.c/.h) | 679 |
| **fic: total hand-authored** | **787** |
| fic: generated C (build/gen) | 371 |
| baseline: hand-written C (.c/.h) | 1047 |
| baseline: hand-written SDF (.system) | 51 |
| **baseline: total hand-authored** | **1098** |

Per-PD ELF sizes (bytes):

| side | PD | text | data | bss |
|---|---|---|---|---|
| fic | eth_outer | 13153 | 56 | 4456 |
| fic | dd | 7269 | 56 | 216 |
| fic | eth_inner | 12657 | 56 | 4456 |
| baseline | eth | 13425 | 48 | 4376 |
| baseline | ddiode | 6326 | 8 | 152 |

(baseline's `eth.elf` serves both eth PDs; fic emits one ELF per PD.)

Image size: fic 2719888 bytes · baseline 2725016 bytes

## Build time (clean, median of 5 runs)

- fic end-to-end (parse → passes → codegen → cross-compile → pack): 268 ms
- baseline (`make clean && make build`): 226 ms

A single sample is noisy on a shared host (cold caches / background load can spike one run well above the rest); both figures are the median of 5 consecutive clean builds (`run.sh`'s `BUILD_REPS`).

Scope parity: both timings end at a bootable image — the baseline's figure includes its Microkit-tool run (hand-written `.system` → image, ~5 ms), fic's includes the equivalent in-process packing *plus* the model front-end and C generation (sub-millisecond in release — see the criterion benches). The remaining gap is compilation fan-out, not the fic compiler: fic compiles each driver TU once per importing PD and links one ELF per PD, while `make` shares objects and reuses `eth.elf` for both eth PDs. Per-invocation gcc/ld cost is the same on both sides; opt-in object sharing (#247) would close most of the gap.

## Caveats

- The fic side is driven by real host traffic over virtio (deterministic); the baseline self-generates from a seeded PRNG, so the two runs are compared by per-side invariants, not trace-identically.
- QEMU timing is indicative, not hardware-representative.
- The baseline logs no inject-side timestamps; the comparable span is fic's forward→deliver diode traversal.
