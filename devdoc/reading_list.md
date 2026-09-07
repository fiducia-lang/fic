# Reading List

Curated papers, tools, and projects the lab has reviewed or plans to review,
organised by topic. Checked boxes mean at least one lab member has read the
work and written the attached summary.

---

## Certified Compilation

Source: [Yan's survey comment on #213](https://github.com/fiducia-lang/fic/issues/213#issuecomment-4921302897)
(2026-07-09), reproduced here so it survives the issue's closure. The topic's
scope on the fic side is the *Certified Compilation* milestone: we own the
Rust implementation and verify it — distinct from adopting a third-party
verified backend (that decision lives in #219 / the compilation-backend
milestone).

### Verified parsing

- [x] **Vermillion** — A verified LL(1) parser generator
  ([Rocq paper](https://drops.dagstuhl.de/entities/document/10.4230/LIPIcs.ITP.2019.24),
  [Isabelle port](https://isa-afp.org/entries/LL1_Parser.html)).
  Formalisation of the parsing table in Rocq; verified termination, soundness
  and completeness.
- [x] **Vest** — the verified parser-combinator approach
  ([repo](https://github.com/secure-foundations/vest),
  [paper, USENIX Security '25](https://www.usenix.org/conference/usenixsecurity25/presentation/cai-yi)).
  Focus on binary data formats specified in VestDSL; VestDSL → Rust is not
  verified, but the Rust implementation with VestLib is verified with Verus
  via implementation-refines-specification.

### Rust program verifiers

- [x] **Aeneas** ([paper](https://dl.acm.org/doi/10.1145/3547647),
  [Lean backend](https://lean-lang.org/use-cases/aeneas/)).
  MIR → lambda calculus (LLBC) → F*/Rocq/Lean 4/HOL4. Historically no
  loops/closures/traits (supported in the latest version). Proof obligations
  and proofs are manual. If we take the reference-implementation +
  refinement approach, we must fill the refinement gap at MIR level —
  analogous to proving equivalence/refinement between two optimisation
  passes, well researched in the LLVM IR space.
- [ ] **Kani** — Rust model checker
  ([repo](https://github.com/model-checking/kani)).
- [x] **Verus** — verifying Rust programs using linear ghost types
  ([paper](https://www.andrew.cmu.edu/user/bparno/papers/verus-ghost.pdf),
  [repo](https://github.com/verus-lang/verus)).
  Exploits Rust's type system and borrow checking: `exec` mode
  (implementation) is augmented with `spec` and `proof` modes in one file;
  ghost variables reference `exec` variables and are stripped after
  compilation, so verification code never affects execution code.
  [VerusBelt](https://dl.acm.org/doi/pdf/10.1145/3808325) further formalises
  the foundation. Also demonstrates ghost-variable rewrites of `Cell`/pointer
  unsafe-Rust code into safe Rust.
  *Open question: does proved code survive multiple rounds of optimisation
  at MIR and LLVM IR?*

### Verified compilation

- [x] **CompCert** ([paper](https://dl.acm.org/doi/10.1145/1538788.1538814),
  [2016 update](https://inria.hal.science/hal-01238879v1/document),
  [AbsInt](https://www.absint.com/compcert/index.htm)).
  A verified optimising C compiler. Correctness = semantic preservation (the
  simulation square + transitivity), proved per pass against formal IR
  semantics. Scope: all of MISRA-C 2004 and almost all of ISO C99; proved
  chain from lexing/parsing (LR(1)) through CLight → assembly, with
  assembly → binary via translation validation. Commercialised and
  [leading in avionics](https://hal.science/hal-05513825/), with system
  certification/qualification collaboration.
- [x] **CakeML** ([POPL '14 paper](https://cakeml.org/popl14.pdf)).

### Compilation validation in practice, for DSLs

- [ ] **Velus** — a formally verified compiler for Lustre, on CompCert
  ([PLDI '17 paper](https://inria.hal.science/hal-01512286/file/velus-pldi17.pdf),
  [project](https://velus.inria.fr)).
- [ ] **Pancake** — verified systems programming made sweeter
  ([PLOS '23 paper](https://dl.acm.org/doi/10.1145/3623759.3624544)).
- [ ] **Towards verifiable system code using a DSL compiled to efficient and
  readable C code** ([LCTES '26 paper](https://dl.acm.org/doi/10.1145/3814943.3816170)).
- [ ] **Translation validation from Signal to C**
  ([Correct System Design, 2000](https://link.springer.com/chapter/10.1007/3-540-48092-7_11)).

### LLVM IR optimisation validation

- [x] **Alive2** — bounded translation validation for LLVM
  ([PLDI '21 paper](https://users.cs.utah.edu/~regehr/alive2-pldi21.pdf),
  [tool](https://github.com/AliveToolkit/alive2)).

### Recommended along the way

1. [hax](https://github.com/cryspen/hax) — another Rust verification tool
   (via Aeneas).
2. [oxilean](https://github.com/cool-japan/oxilean) — a Rust-native Lean
   project.
3. [rocq-of-rust](https://github.com/formal-land/rocq-of-rust) — Formal
   Land's Rocq-of-Rust (Formal Land is an auditing company in the crypto
   space).
4. [Verified LR(1) parsers](https://dl.acm.org/doi/10.1007/978-3-642-28869-2_20).
5. [Michael Norrish's verified SLR parser](https://users.cecs.anu.edu.au/~aditi/esop09_submission_16.pdf).
6. [A verified Earley parser](https://drops.dagstuhl.de/storage/00lipics/lipics-vol309-itp2024/LIPIcs.ITP.2024.31/LIPIcs.ITP.2024.31.pdf)
   (ITP '24).
