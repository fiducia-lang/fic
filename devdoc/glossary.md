# Glossary

Design vocabulary used across the fic issues, the tech report
(`manuscripts/techreport/`), and the compiler source. Settled 2026-09-07
(issues #332/#333/#334, tech report §Compilation Backend); use these
terms in new issues, PRs, and docs.

## Core terms

**orchestration** — the generated per-PD code that owns the event loop
and all communication: the `init()`/`notified()` bodies, channel
dispatch, and every `microkit_*`/`seL4_*` call, lowered from the `.fi`
process algebra via the Ccfg. Matches the `Orchestration` IR type
(`src/fir/ccfg.rs`, one per PD) and `src/ast/process.rs`'s own framing
("a process is the orchestration layer of a Fiducia protection
domain"). The orchestration communicates; foreign functions compute.

**foreign implementation** — one imported unit of non-Fiducia code (a
`.c`/`.h`/`.rs`, eventually `.pnk` file, one per `import` declaration
in a `.fi` program). The tech report has used this term since before
the vocabulary pass. *Never abbreviate to "FI"* — it collides with the
`.fi` file extension, which names the orchestration source, i.e. the
opposite side of the boundary.

**foreign function** — an individual callable inside a foreign
implementation, reached from a computation event (`alias.fn(...)`).
Matches standard FFI ("foreign function interface") usage. Use
"foreign implementation" for the unit, "foreign function" for the
call.

**Ccfg** — Communicating Control-Flow Graph: the compiler IR between
the AST and all backends (`src/fir/`, PR #313, issue #333). One Ccfg
per bound entry point; locations are bare control points; transitions
carry a guard (`ast::Expr`) plus comm/comp (`ast::Event`, reused
as-is). All semantic lowering happens once, into the Ccfg; backends
are emitters over it.

**emitter** — any backend that walks the Ccfg and produces target text
(XTA, C, Pancake). The second half of the *lower once / emit many*
split, matching `src/emit/` and the `--emit=` flags. The invariant
with teeth: emitters make syntax decisions only — if a backend needs
semantic information the Ccfg does not carry, fix the IR, not the
backend. (Today's `src/uppaal/lower.rs` and `src/emit/c.rs` predate
the Ccfg and are *not* yet emitters by this definition — issue #334
tracks the migration.)

**extraction** — reserved for the *verified* emitter path: producing
executable code whose correspondence to the mechanised semantics is
anchored by proof (the eventual Pancake emitter once the
`unfold(Ccfg) ≈ llts` correspondence exists — issues #147, #213,
#332). Aligned with the CAV paper framing ("extraction fidelity"). Do
not use it for today's unverified C emission — the word's job is to
distinguish the path that carries a proof from the ones that don't.

**transpiling** — whole-language, source-to-source translation between
surface languages (Fiducia→Pancake as a standalone translation, issue
#326; `pancake2viper`). Not the right word for Ccfg backends: emitting
a verification model isn't transpiling, and §Compilation's
direct-to-binary ambition is precisely to stop being source-to-source.

**shim** — a generated thin adapter reconciling two calling
conventions at the FFI boundary; concretely, the per-function
marshalling code a Pancake foreign call needs (the `ffiouter_*`
pattern in micro-pan's `libmicrokitpnk`, hand-written there, compiler
output here once the signature table #296 exists). Standard industry
term, used in its standard sense.

**llts** — Local Labelled Transition System: the planned verification
IR mirroring `Lean4Corefi/CoreFi/{Llts,Glts}.lean`, capturing CoreFi's
small-step semantics as structured data (issue #147). The layer the
Lean translation-validity proof anchors on; not reached yet. The
`summarise` stage (#149) fills its computation events with
assignment-only Blocks.

## Deprecated terms (map old → new)

These appeared in earlier issues, PR comments, and drafts; prefer the
replacements in anything new.

| Old | New | Why |
|---|---|---|
| spine | orchestration | ad hoc coinage; "orchestration" was already the codebase's own term |
| leaf (code/functions) | foreign function(s) / foreign implementation(s) | aligns with the tech report's existing vocabulary |
| printer | emitter | matches `src/emit/` and `--emit=`; same thinness invariant |
| EFSM (as the IR's name) | Ccfg | the #190 EFSM-crate plan was superseded by the in-tree Fir/Ccfg design (PR #313, issue #333) |
