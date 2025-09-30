# fiducia-lang
This repo hosts the sources to the fiducia language: the design, parser, compiler and examples.

## Design goals
- We will treat (shared) `memory region`s and `mapped memory regions` in `protection domains` (short as `PD`) as objects for capability resources where security levels, i.e. `High` and `Low` are labeled.
- Default security policies are enforced via type checking over (shared) `memory region` and their mappings pointers (a.k.a. `mapped memory regions`) in each `protection domain`.
- `Channel`s are the orchetration of communications among `protection domains` where system level (inter-PD) of **information flow** is implemented, assuming isolation of memories among PDs is enforced by seL4 kernel.
- Information flow within a PD, where we would call it, **local information flow** should be potentially revealed by code-level taint analysis which is not in the scope of Fiducia language design for now.
