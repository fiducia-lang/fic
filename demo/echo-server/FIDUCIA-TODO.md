# FIDUCIA-TODO

What `fic` (and the CoreFi formalisation) needs in order to:

1. parse and check the `.fis` / `.fi` files in this folder,
2. discharge deadlock-freedom by construction (CoreFi Theorem 4.1),
3. emit a UPPAAL model (`fic --emit=uppaal`) for richer property checks,
4. emit a PROMELA model (`fic --emit=promela`) so Spin can be run on the
   same artefact for cross-checking.

Items are tagged `[lang]`, `[check]`, `[emit]`, or `[theory]`.
Many items are explicit in the CoreFi paper (§3 alts/glts, §4 Wf, §5
choreography) but absent from the current Rust compiler. This file is
the gap.

---

## 1. Surface language extensions

- [ ] `[lang]` **Handler block grammar in `.fi`.** Today every `.fi`
  file binds mapping addresses via the auto-emitted setvar convention
  (`<mapping>_vaddr` etc., #168) and delegates the
  handler body to imported C/Pancake. The CoreFi process language
  (`c!e`, `c?x`, `[b] ρ`, `ρ ⊓ ρ'`, `μX. ρ`, `;`, `√`) needs a
  surface form. Suggested grammar (used in this folder):

      handler { <process-term> }
      <process-term> ::= skip
                      |  break
                      |  tau ; <pt>
                      |  <chan>?  ; <pt>
                      |  <chan>!  ; <pt>
                      |  loop <pt>
                      |  <pt> + <pt>           // external choice
                      |  [<expr>] <pt>         // guarded
                      |  { <pt> ; <pt> ; ... } // sequencing
                      |  <impl-call> ; <pt>

  Affects `src/parser/program.rs`, `src/parser/ast.rs`, `STRUCTURE.md`.

- [ ] `[lang]` **Unidirectional channel arrow `Chan c = p1 -> p2;`.**
  Current Fiducia uses bidirectional `<->`. CoreFi requires unique
  sender/receiver per channel (`p_s(c) ≠ p_r(c)`, paper §4.1). Either
  add `->` and deprecate `<->`, or keep `<->` as sugar that desugars
  to a sender/receiver pair and a Wf check.

- [ ] `[lang]` **Channel buffer capacity `Chan c : N = ...`.** The
  bounded-async semantics referenced by Wf1 needs an `N_c ≥ 1`
  declaration per channel. The data-diode demo currently has no such
  field; without it, the compiler cannot know whether a channel is
  sync (`N=0`), async-bounded, or async-unbounded.

- [ ] `[lang]` **Distinguish `verified` vs `trusted` PDs.** A PD that
  uses `import "..."` for its handler is opaque to Wf checking. Either:
  (a) require `handler { ... }` for any PD that should participate in
  Wf1–3, or
  (b) allow an explicit abstract handler annotation (`abstract
  handler { ... }`) alongside `import` so that the imported C is
  declared to refine the abstraction. Only (a) gives end-to-end
  guarantees without a refinement proof.

- [ ] `[lang]` **Per-PD local state declaration.** CoreFi local stores
  $\sigma^p$ are implicit in the paper but the Spin models have
  explicit per-PD locals (`unsigned stored : 2`, `bit notify_eth`).
  Surface as:

      state { x : nat[2] = 0; flag : bool = false; }

- [ ] `[lang]` **Internal `if ... then ... else`** distinct from `+`
  external choice. The paper uses `[b]ρ` for guarded *external*
  branches; an `if` for control-flow on local state would help when
  porting Spin idioms that mix `if/fi` with `do/od`.

---

## 2. Well-typedness checks

- [ ] `[check]` **Wf1 (channel engagement).** For each channel `c` and
  each loop in `p_s(c)` / `p_r(c)`'s handler whose body involves `c`,
  the body contains at least one `c!` / `c?` and `N_c ≥ 1`. Implement
  in `src/validate.rs` as a per-PD AST walk; emit a `Diagnostic`
  pointing at the loop body when violated.

- [ ] `[check]` **Wf2 (acyclicity of channel dependency graph).** Build
  the graph `G = (P, {(p_r(c), p_s(c)) | c ∈ C})` and check it is a
  DAG. **Crucial caveat:** the echo-server topology in this folder
  has cycles (every paired free/active pair forms one). See
  §"Wf2 vs paired free/active queues" below for the resolution.

- [ ] `[check]` **Wf3 (choice partition).** For every external choice
  in every handler:
  - *Branch disjointness.* For two branches offering the same event
    `ℓ`, their guards must satisfy `b_i ∧ b_j ⇒ false`. This needs an
    SMT call (Z3 via `z3-rs` or similar) once guards are non-trivial;
    a syntactic check covers `b` and `¬b` pairs cheaply.
  - *Exhaustiveness.* `b_1 ∨ ... ∨ b_n ⇔ true`. Same SMT call.
  In the simple form used in this folder (each branch begins with a
  distinct `c?` event) the disjointness condition is trivially met
  per the paper's "branches offering distinct events impose no
  constraint" rule and only exhaustiveness needs checking.

- [ ] `[check]` **Cross-PD consistency.** Verify that for every Chan
  declaration, the named sender PD's handler contains at least one `c!`
  and the receiver's contains at least one `c?`. Today even at the
  topology level there is no such check.

---

## 3. Wf2 vs paired free/active queues — design decision needed

The sDDF echo server uses paired channels in both directions:
`eth_rx_active` (driver→virt_rx) and `eth_rx_free` (virt_rx→driver),
and similarly between every adjacent pair. This produces cycles in
the channel dependency graph: `virt_rx` waits for `eth_driver` on
`eth_rx_active`, and `eth_driver` waits for `virt_rx` on `eth_rx_free`.
**CoreFi's Wf2 as currently stated rejects this topology.**

This is the single biggest theoretical question for applying CoreFi
to sDDF-style systems. Three resolutions, in increasing order of
work:

- [ ] `[theory]` **(R1) Topology rewrite.** Replace each paired
  free/active with a single bidirectional descriptor protocol so the
  graph is acyclic. Loses the sDDF symmetry; not really an option for
  modelling existing systems.

- [ ] `[theory]` **(R2) Relax Wf2 for async-bounded cycles.** A cycle
  in the dependency graph is *safe* if every edge in the cycle is on a
  channel whose buffer can hold at least one in-flight value, *and*
  no PD on the cycle can park itself awaiting a channel without first
  emitting on its outgoing cycle edge. This is provable but the new
  Wf2 statement is more involved; would need a paper-level extension.

- [ ] `[theory]` **(R3) Encapsulate the suppression protocol in the
  channel primitive.** Treat each "logical channel pair" (free+active)
  as a single CoreFi channel implemented by sDDF's flag-suppression
  protocol — which is *itself* deadlock-free (sDDF's existing Spin
  proofs). Wf2 then operates over logical channels and the dependency
  graph is acyclic again. This is the cleanest layered story but
  needs a richer channel kind in the surface: e.g.
  `Chan c : sddf_flow = p1 <=> p2;` with a registered protocol.

Recommended: pursue (R3) — it preserves the layered verification
architecture (Fiducia at the application layer, Spin at the transport
layer) and avoids reproving what sDDF already proved.

---

## 4. Compiler internals — alts and glts

Per the paper §3, the verification artefact is the abstracted local
LTS (alts) per PD plus the composed global LTS (glts).

- [ ] `[check]` **Build local LTS (`llts`)** from each handler AST.
  States = handler control points; transitions labelled with channel
  events, guards, and τ.

- [ ] `[check]` **Abstract to alts.** Apply Hide, Collapse, Seq rules
  (paper §3) to produce per-PD `alts` exposing only channel events
  (possibly guarded `[b]ℓ`) and big-step τ.

- [ ] `[check]` **Compose into glts** via the rules in Table
  "sos-compose" (paper §3). This is the artefact consumed by all
  emit backends below.

- [ ] `[check]` **Reachability/coverage caps.** Practical limits on
  glts size; if a PD's alts is unbounded (e.g. counters with no
  syntactic upper bound), report and refuse to emit.

---

## 5. Emit backends

### `fic --emit=uppaal`

- [ ] `[emit]` **One UPPAAL template per PD.** Each PD's alts becomes a
  UPPAAL timed automaton (locations = alts states, edges = alts
  transitions). Untimed by default; clocks added only if the surface
  carries a `timing { ... }` block (future work).
- [ ] `[emit]` **Channels.** Each Fiducia Chan becomes a UPPAAL
  binary synchronisation channel (`c!`/`c?`). Buffered channels with
  `N > 0` are encoded via auxiliary "buffer automata" since UPPAAL
  channels themselves are rendezvous.
- [ ] `[emit]` **Guards.** Boolean expressions on transitions; PD
  state declared in the template's `int` locals.
- [ ] `[emit]` **Output `.xml`** in the UPPAAL 4.x format
  (`<nta><declaration>...<template>...<system>...`). One file per
  system. Optional companion `.q` file with sample queries:

      A[] not deadlock                  // safety
      A[] (forall (i : pd_t) i.alive)
      eth_driver.processing --> client.received   // leads-to

- [ ] `[emit]` **Self-test harness.** `fire --check=uppaal` runs
  `verifyta` on the emitted XML and reports.

### `fic --emit=promela`

- [ ] `[emit]` **One `proctype` per PD.** alts → PROMELA `do :: ... od`.
- [ ] `[emit]` **Channels.** `Chan c : N = p1 -> p2;` → `chan c = [N]
  of {bit};` with a 1-bit notification payload (matching the sDDF
  Spin convention).
- [ ] `[emit]` **Guards.** PROMELA `if :: b -> ... :: else fi`.
- [ ] `[emit]` **Output `.pml`.** Companion `Makefile` runs
  `spin -a`, `cc -O2 -DSAFETY -DCOLLAPSE -o pan pan.c`, `./pan`.
- [ ] `[emit]` **State-explosion mitigations.** Default to COLLAPSE,
  expose `--bitstate` flag for the RxTx-style combined models that
  sDDF observed cannot be exhaustively verified.

### `fic --emit=lean`

- [ ] `[emit]` **Lean 4 term** for the system, importable into
  Lean4Corefi for direct Theorem 4.1 / 4.2 instantiation. Each PD
  becomes a `def` over the CoreFi inductive type for process terms;
  the system declaration becomes a `def` over the system type.
  Unblocks "the proof is the type-check" workflow without leaving
  Lean.

---

## 6. Channel primitive — what to do with sDDF's flag suppression

The Spin models in `sddf/examples/echo_server/models/` verify the
**signalling protocol** that implements an abstract notify-on-write
channel using shared-memory queues + 1-bit notifications + suppression
flags. CoreFi/Fiducia treats channels as primitive — that protocol is
below the abstraction.

Two concrete tasks:

- [ ] `[theory]` **State the channel contract.** Write down precisely
  what guarantee Fiducia assumes its `Chan` primitive provides
  (something like: "if the producer pushes and the consumer is
  blocked on the channel, the consumer will eventually be woken").
  This contract is the proof obligation the sDDF Spin models
  discharge.

- [ ] `[lang]` **Channel kinds.** Allow the surface to name *which*
  channel implementation backs a Chan: `microkit_signal`,
  `sddf_flow` (paired free/active with flag suppression), `pancake`,
  etc. Each kind carries its own assumed contract and links to the
  proof artefact that discharges it. Today all channels are assumed
  to be one indistinguishable thing.

---

## 7. Layered verification story (paper-level)

The pitch we want to make:

> *sDDF verifies the network signalling protocol with hand-built Spin
> models, specific to a single concrete system instance. We show the
> same deadlock-freedom property for the same echo server, parametric
> in all program-level choices, by Fiducia type-checking. The two
> results compose: Fiducia gives application-layer deadlock freedom
> (channels behave abstractly); sDDF's Spin proofs give transport-layer
> deadlock freedom (channel primitives implement the abstraction);
> seL4's Isabelle/HOL proofs give kernel-primitive correctness; CompCert
> / CakeML give compiler correctness for the C / Pancake handlers.*

For this folder to be a credible demonstration of the pitch:

- [ ] `[theory]` Mechanise Theorem 4.1 instantiation for the echo server
  in `Lean4Corefi`. (Once items 1–5 above let `fic --emit=lean`
  produce the term automatically, this is one Lean file.)
- [ ] `[theory]` Cite the existing sDDF Spin proofs for the channel
  contract; do *not* attempt to re-verify the protocol in Fiducia.
- [ ] `[theory]` Write the composition lemma: "if every channel
  primitive satisfies the contract in §6 and every PD passes Wf1–3,
  the composed system has no reachable deadlock state in the Microkit
  semantics."

---

## 8. Quick wins (small, useful next steps)

These can be done independently of the bigger language work and would
make this folder usable as a paper artefact:

- [ ] `[emit]` Hand-translate one of these `.fi` files to a UPPAAL XML
  by hand to validate the intended emission shape; this is the
  acceptance test for §5.
- [ ] `[emit]` Hand-translate to PROMELA and diff against the existing
  sDDF `.pml` — the structural overlap (or divergence) is informative.
- [ ] `[check]` Implement Wf2 acyclicity check on the topology alone
  (`.fis` only, ignoring handler bodies) — this immediately surfaces
  the paired-queue cycle problem (§3) and motivates resolution R3.
- [ ] `[lang]` Even before the full handler grammar lands, accept and
  ignore (with a warning) `handler { ... }` blocks in `.fi` — gives
  external tools a stable place to attach.
