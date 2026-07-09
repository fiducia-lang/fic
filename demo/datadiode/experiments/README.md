# Experiment: fic-generated vs hand-written data diode

Compares the fic-generated datadiode (`tests/datadiode`) against the
original hand-written Microkit implementation
(`~/Development/data-diode`) on execution conformance, performance, code
size, and build time — plus the qualitative differences below. Feeds the
codegen-evaluation story (PLDI scoping).

## Subjects

| | fic-generated | hand-written baseline |
|---|---|---|
| source | `tests/datadiode` (.fis/.fi + narrow drivers) | `$DATADIODE_BASELINE` (default `~/Development/data-diode`) |
| build | `fic … --board qemu_virt_aarch64 --build-profile debug` | `make build` |
| entry points / dispatch | generated per-PD state machines | hand-written `init()`/`notified()` |
| traffic | real frames from the host over two virtio-net dgram netdevs (`host/inject.py`) | same — the baseline is now virtio + host-driven too (data-diode#4) |

## Run

```bash
# needs: qemu-system-aarch64, MICROKIT_SDK, GCC/LD (the AArch64 cross
# toolchain — .cargo/config.toml provides them under cargo; export them
# for a bare shell), and the baseline repo checked out.
./experiments/datadiode/run.sh          # writes results/report.md
RUN_SECS=20 DATADIODE_BASELINE=/path ./experiments/datadiode/run.sh
```

`run.sh` builds both images (timed), then runs each with two virtio-net
dgram netdevs driven by `host/inject.py` (data-diode#4 gave the baseline
the same host-driven setup, so both see identical traffic), and
`analyze.py` folds in the host-observed forwarding result, checks the
conformance invariants (exiting non-zero on any violation), and writes
the report. A sample from a real run is committed as
[`sample-report.md`](sample-report.md).

## Dimensions & metrics

- **Execution conformance** — fic: black-box from the host (foreign
  frames injected on the outer NIC arrive on the inner NIC; an
  inner-side injection never reaches the outer NIC), cross-checked
  against the serial pipeline log (forward → pass → deliver, length
  preserved, every pass one-way). baseline: its own log invariants.
- **Performance** — fic per-frame diode traversal (forward→deliver, with
  pass/deliver deltas) from `cntpct_el0` timestamps; baseline inner-side
  send spacing; clean build times.
- **Code size** — SLOC (blank/comment-stripped) split into
  hand-authored (fic: model + drivers; baseline: C + `.system`) vs
  generated; per-PD ELF text/data/bss; image bytes.

## Caveats

- Both sides see the same deterministic host traffic over virtio, run
  sequentially against the same host ports.
- QEMU timing is indicative only; the baseline emits no per-stage
  timestamps, so only the fic pipeline's diode-traversal latency is
  measured.
- The baseline logs no inject-side timestamps, so end-to-end latency is
  measured on the fic side only.
- The comparison is not adversarial about logging overhead: both sides
  log one line per event on the measured paths.

## Qualitative comparison

**Defects excluded by construction.** Bugs present in the hand-written
lineage that the fic version makes impossible or catches at build time:

| Hand-written defect | fic counterpart |
|---|---|
| `.fis`/`set_buffer` bound both rings to `o2d` (reference bug) | each channel's buffer is a distinct region symbol; the mixup is unrepresentable |
| `has_msg` read an undefined `index` | receive dispatch and binders are generated; ring cursors live in one driver TU |
| C struct layout silently diverging from the model's sizes | generated `_Static_assert`s fail the build (caught a real 6-vs-8-byte `Message` divergence during bring-up) |
| channel topology errors (cycles, dangling endpoints) | WF2 acyclicity + name resolution reject at compile time |
| High→Low mapping leaks | information-flow typecheck |
| busy-wait livelock in the diode's full-downstream case | surfaced by the model's guarded-choice review in #245 (the guard structure makes the no-progress branch explicit) |

**Trusted hand-written surface.** The fic side hand-writes ~175 lines of
model + ~760 lines of narrow, parameter-matching driver helpers with no
control flow between events; the baseline hand-writes ~1350 lines
including all dispatch, ring protocols spread across PDs, and the SDF.
Control-flow bugs move from C into a checked model.

**Models.** The baseline ships a separately hand-made UPPAAL model and
Isabelle proofs — artifacts that can drift from the C. fic generates its
UPPAAL/XTA model from the same source that generates the C
(`--emit=xta`), so the model-code gap is structural, not manual (the
remaining gap — generated C vs generated model — is the extraction-
fidelity question, CAV scoping).
