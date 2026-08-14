<!--
    Copyright 2026, Fiducia/ANU

    SPDX-License-Identifier: BSD-2-Clause
-->

# Known issues: building and using SpinS/LTSmin on this machine

Collected here so the next attempt doesn't have to rediscover any of
these. All found empirically while getting
[`echo_server_tx_single_ltsmin.pml`](echo_server_tx_single_ltsmin.pml)
through SpinS on this machine (Apple Silicon macOS).

## Building LTSmin (which vendors SpinS) on Apple Silicon

1. **Shallow `git clone` doesn't fetch submodules.** LTSmin vendors
   `ltl2ba`, `scoop`, and `spins` as git submodules — a plain `git clone
   --depth 1` leaves them empty, and `configure` silently reports "no
   configuration information is in ltl2ba" rather than failing loudly.
   Fix: `git submodule update --init --recursive` before configuring.

2. **A vendored `lemon.c` (SQLite's parser generator) uses 1990s K&R-style
   function definitions**, which C23 removed from the language entirely.
   `autoconf`'s `AC_PROG_CC` auto-selects `-std=gnu23` (appended to
   whatever `CC` you supply, so `CC="cc -std=gnu17"` doesn't override it —
   the auto-appended flag comes after and wins). Fix: pass the override via
   `CFLAGS` instead, which is applied after `CC`'s own flags: `./configure
   CFLAGS="-g -O2 -std=gnu17"`.

3. **`src/mc-lib/atomics.h` hardcodes x86 assembly** (`mfence`, `pause`)
   with no ARM64 path at all — a hard compile error on Apple Silicon
   ("unrecognized instruction mnemonic"). Small, contained fix (everything
   else in that file uses portable GCC/Clang builtins): guard both macros
   with `#if defined(__aarch64__) || defined(__arm64__)`, using `dmb ish`
   in place of `mfence` and `yield` in place of `pause`.

4. **Running `prom2lts-seq`/`prom2lts-mc` needs the `spins` wrapper script
   on `PATH`** (`src/scripts/spins`, which shells out to `java -cp
   spins.jar spins.Compile`) plus a working `java`. Without it: `sh: spins:
   command not found`, surfaced as an opaque `assertion "ret == 0" failed`
   from `prom-pins.c`.

## Promela constructs SpinS doesn't support, or gets wrong

1. **`unsigned : N` bitfield type isn't supported at all.** Parse error:
   `Could not find a type with name: unsigned`. No workaround needed for
   models that don't rely on bitfield auto-wrap — just use `byte`/`int`
   instead (see `echo_server_tx_single_ltsmin.pml`'s header for a case
   where this was confirmed behaviorally free).

2. **A channel accessed through a struct field crashes SpinS.** Any
   `chan` declared inside a Promela `typedef` and accessed as
   `instance.field` (e.g. `X.notification ! 1`) crashes with
   `AssertionError: Channel operation on non-channel`
   (`ChannelReadAction.java`/`LTSminTreeWalker.java`). Fix: hoist the
   channel out of the struct into a standalone global variable — same
   channel semantics, just not struct-embedded.

3. **`priority` is silently ignored — no warning, no error — and this is
   the dangerous one.** Spin's `priority` keyword genuinely restricts
   which interleavings even *native* Spin's own exhaustive verification
   considers (confirmed empirically: stripping `priority` from a model
   that used it made native Spin itself find a previously-hidden
   deadlock) — it is not just a simulation-mode hint, as this project
   previously assumed. SpinS doesn't implement it at all, and explores
   every interleaving `priority` was meant to exclude, with no indication
   that anything was skipped or interpreted differently. Result: a model
   that is genuinely deadlock-free *under its own intended semantics*
   (which include the priority-based scheduling restriction) can produce
   a **false-positive deadlock report** from SpinS. Confirmed directly:
   `echo_server_tx_single_ltsmin.pml` reported `deadlock () found at depth
   24!` while still using `init priority 2`; after removing `priority`
   entirely (replacing the runtime-ordered `init` block with load-time
   scalar initializers — no ordering dependency left for either tool to
   get wrong), SpinS ran the full state space with zero deadlocks found,
   confirming the earlier report was an artifact of the unimplemented
   `priority` semantics, not a real bug.

   **Practical implication for any future model fed to SpinS**: don't use
   `priority` for anything semantically load-bearing (e.g. forcing
   initialization to run before other processes' first step). Use
   load-time variable initializers (`bit x = 1;`, evaluated before any
   process starts) instead — they need no runtime scheduling guarantee at
   all, so there's nothing for SpinS to silently drop.

## Cross-tool state counts don't match, on the same model

Not a bug in either tool, just worth remembering before comparing numbers
across tools: SpinS/LTSmin's `prom2lts-seq` reported 70,833,869 states for
`echo_server_tx_single_ltsmin.pml`; native Spin's own exact search on the
*identical* file reported 140,599,130. Same design, same 0-errors
verdict, different raw state counts — consistent with every other
cross-tool comparison in this project (NuSMV vs. SPIN vs. TLC also never
agree exactly on raw counts for equivalent designs). Compare pass/fail
verdicts and state-space *shape*, not raw counts, across tools.

## `opaal` (the Uppaal-to-PINS front-end) is effectively unobtainable as-is

The idea explored in this directory's own README ("since our Uppaal model
... has a PINS front-end (`opaal`) ... routing both through LTSmin's common
backend opens the door to genuine cross-tool equivalence checking") turns
out to be blocked before it starts: `opaal` itself can't currently be
built.

- LTSmin's own bundled installer, `contrib/install_opaal_osx.sh`, depends
  on `bzr` (Bazaar VCS) and Python 2.7 to fetch and build `opaal`/`pydbm`/
  `pyuppaal` from Launchpad (`bzr branch lp:opaal`, etc.) — neither `bzr`
  nor `python2` is installed on this machine, and both are effectively
  deprecated (Python 2 EOL since 2020; Bazaar itself long since
  superseded).
- No real GitHub mirror exists. The only GitHub hit,
  `opaal-modelchecker/opaal`, is an empty placeholder repo — its one file
  (`readme.md`) just points back to the same Launchpad Bazaar URL.
- Launchpad's project/branch pages for `opaal` still resolve (HTTP 200),
  but the actual source is only fetchable through the `bzr` client itself —
  no plain tarball/HTTP download link was found. The installer also pulls
  a separate `UPPAAL-dbm-2.0.8-opaal3.tar.gz` from `mcc.uppaal.org`, an
  equally old, untested dependency.

**Net effect**: getting `opaal` working would mean installing an EOL VCS
client and an EOL Python major version, hoping a decade-old tarball URL
still resolves, then likely patching 2013-era C++/Python (old libstdc++
ABI assumptions, `-fpermissive`-era compiler flags) for a modern toolchain
— a similar order of effort to the SpinS/LTSmin Apple-Silicon porting work
above, but with materially less confidence of even reaching a working
build, since two separate pieces of infrastructure (Launchpad's Bazaar
hosting and the old DBM tarball host) would both need to still be
functional, not just LTSmin's own build.

**Suggested future work, if this is ever revisited**: rather than trying
to resurrect `opaal` specifically, a better investment is probably
upgrading LTSmin's own toolchain more broadly (the project is otherwise
usable here once the Apple-Silicon build fixes above are applied) —
either finding/writing a modern Uppaal-XML-to-PINS front-end, or patching
`opaal` forward onto Python 3 and a currently-maintained UPPAAL DBM
library, rather than depending on infrastructure (Launchpad Bazaar
hosting, `mcc.uppaal.org`) that may not be there next time either.
