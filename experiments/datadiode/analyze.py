#!/usr/bin/env python3
"""Analyze the fic-generated vs hand-written datadiode QEMU runs.

Parses both serial-log dialects into normalized events, checks the
conformance invariants per side, and writes a markdown report covering
conformance, performance, code size, and build time. Exits non-zero if
any conformance invariant fails, so run.sh doubles as a check.

Stdlib only.
"""

import argparse
import re
import subprocess
import sys
from datetime import date
from pathlib import Path

CNT_HZ = 62_500_000  # qemu virt generic timer (cntfrq_el0)

# ── log parsing ─────────────────────────────────────────────────────────


def parse_fic(log: str):
    """The fic fixture's dialect (tests/datadiode README event table)."""
    ev = []
    inject_class = None
    for line in log.splitlines():
        m = re.match(r"simulate: packet_type=\d+ -> (\w+)", line)
        if m:
            inject_class = m.group(1)
            continue
        m = re.match(r"simulate: Generated \w+ packet #(\d+).* t=0x([0-9a-f]+)", line)
        if m:
            ev.append(("inject", inject_class, None, int(m.group(2), 16)))
            continue
        m = re.match(r"eth_outer: Packet received len=0x([0-9a-f]+)", line)
        if m:
            ev.append(("rx", None, int(m.group(1), 16), None))
            continue
        m = re.match(r"eth_outer: forward -> o2d len=0x([0-9a-f]+) t=0x([0-9a-f]+)", line)
        if m:
            ev.append(("forward", None, int(m.group(1), 16), int(m.group(2), 16)))
            continue
        m = re.match(r"dd: pass (\S+) -> (\S+) len=0x([0-9a-f]+) t=0x([0-9a-f]+)", line)
        if m:
            ev.append(
                (
                    "pass",
                    f"{m.group(1)}->{m.group(2)}",
                    int(m.group(3), 16),
                    int(m.group(4), 16),
                )
            )
            continue
        if line.startswith("dd: can't pass buffer"):
            ev.append(("drop", None, None, None))
            continue
        m = re.match(r"eth_inner: delivered len=0x([0-9a-f]+) t=0x([0-9a-f]+)", line)
        if m:
            ev.append(("deliver", None, int(m.group(1), 16), int(m.group(2), 16)))
            continue
        m = re.match(r"(\w+): Packet sent to network len=0x([0-9a-f]+) t=0x([0-9a-f]+)", line)
        if m:
            ev.append(("sent", m.group(1), int(m.group(2), 16), int(m.group(3), 16)))
            continue
        m = re.match(r"eth_outer: got input frame len=0x([0-9a-f]+)", line)
        if m:
            ev.append(("input", None, int(m.group(1), 16), None))
    return ev


def parse_baseline(log: str):
    """The hand-written baseline's dialect (data-diode repo)."""
    ev = []
    inject_class = None
    sender = None
    for line in log.splitlines():
        m = re.match(r"simulate: packet_type=\d+ -> (\w+)", line)
        if m:
            inject_class = m.group(1)
            continue
        m = re.match(r"simulate: Generated (\w+) packet #(\d+)", line)
        if m:
            ev.append(("inject", inject_class, None, None))
            continue
        if re.match(r"eth_outer: Packet received", line):
            ev.append(("rx", None, None, None))
            continue
        m = re.match(r"(\w+): sending -- tbd_index: 0x[0-9a-f]+ - 0x([0-9a-f]+)", line)
        if m:
            sender = m.group(1)
            ev.append(("sent", sender, None, int(m.group(2), 16)))
            continue
        if re.match(r"eth_outer:\s+got input notification", line):
            ev.append(("input", None, None, None))
            continue
        if line.startswith("PASS: outer can't pass buffer"):
            ev.append(("drop", None, None, None))
            continue
        if line.startswith("PASS: inner"):
            ev.append(("reverse", None, None, None))
        if "dropping packet, no space in channel buffer" in line:
            ev.append(("fwd_drop", None, None, None))
    return ev


# ── conformance ─────────────────────────────────────────────────────────


def kinds(ev, k):
    return [e for e in ev if e[0] == k]


def klass(ev, c):
    return [e for e in ev if e[0] == "inject" and e[1] == c]


def check(failures, ok, msg):
    line = f"- {'PASS' if ok else '**FAIL**'} — {msg}"
    if not ok:
        failures.append(msg)
    return line


def conformance_fic(ev, failures):
    fwd, ping, data = klass(ev, "FORWARD"), klass(ev, "PING"), klass(ev, "DATA")
    forwards, passes = kinds(ev, "forward"), kinds(ev, "pass")
    drops, delivers = kinds(ev, "drop"), kinds(ev, "deliver")
    inner_sent = [e for e in kinds(ev, "sent") if e[1] == "eth_inner"]
    outer_sent = [e for e in kinds(ev, "sent") if e[1] == "eth_outer"]

    lines = ["### fic-generated"]
    lines.append(
        check(
            failures,
            len(forwards) == len(fwd),
            f"every FORWARD staged into o2d ({len(forwards)}/{len(fwd)})",
        )
    )
    lines.append(
        check(
            failures,
            len(passes) + len(drops) == len(forwards),
            f"diode pass+drop accounts for every forward ({len(passes)}+{len(drops)}/{len(forwards)})",
        )
    )
    lines.append(
        check(
            failures,
            len(delivers) == len(passes) == len(inner_sent),
            f"every pass delivered and transmitted inner-side ({len(passes)}/{len(delivers)}/{len(inner_sent)})",
        )
    )
    length_ok = all(
        f[2] == p[2] == d[2] for f, p, d in zip(forwards, passes, delivers)
    )
    lines.append(
        check(failures, length_ok, "length preserved forward → pass → deliver (per frame, in order)")
    )
    lines.append(
        check(
            failures,
            len(outer_sent) == len(ping) + len(data),
            f"outer transmissions = PING replies + DATA sends ({len(outer_sent)}/{len(ping)}+{len(data)})",
        )
    )
    reverse = [e for e in passes if e[1] != "o2d->d2i"]
    lines.append(
        check(failures, not reverse, "diode invariant: every pass flows o2d → d2i, none reverse")
    )
    return lines, {"FORWARD": len(fwd), "PING": len(ping), "DATA": len(data)}


def conformance_baseline(ev, failures):
    fwd, ping, data = klass(ev, "FORWARD"), klass(ev, "PING"), klass(ev, "DATA")
    drops, fwd_drops = kinds(ev, "drop"), kinds(ev, "fwd_drop")
    inner_sent = [e for e in kinds(ev, "sent") if e[1] == "eth_inner"]
    outer_sent = [e for e in kinds(ev, "sent") if e[1] == "eth_outer"]

    lines = ["### hand-written baseline"]
    lines.append(
        check(
            failures,
            len(inner_sent) + len(drops) + len(fwd_drops) == len(fwd),
            f"every FORWARD delivered inner-side or explicitly dropped ({len(inner_sent)}+{len(drops)}+{len(fwd_drops)}/{len(fwd)})",
        )
    )
    lines.append(
        check(
            failures,
            len(outer_sent) == len(ping) + len(data),
            f"outer transmissions = PING replies + DATA sends ({len(outer_sent)}/{len(ping)}+{len(data)})",
        )
    )
    lines.append(
        check(
            failures,
            not kinds(ev, "reverse"),
            "diode invariant: no inner → outer pass events",
        )
    )
    return lines, {"FORWARD": len(fwd), "PING": len(ping), "DATA": len(data)}


# ── performance ─────────────────────────────────────────────────────────


def us(ticks):
    return ticks * 1_000_000 / CNT_HZ


def perf_fic(ev):
    fwd_injects = [e for e in ev if e[0] == "inject" and e[1] == "FORWARD"]
    forwards, passes, delivers = kinds(ev, "forward"), kinds(ev, "pass"), kinds(ev, "deliver")
    rows = []
    for i, (inj, f, p, d) in enumerate(zip(fwd_injects, forwards, passes, delivers), 1):
        rows.append(
            f"| {i} | {d[3] - inj[3]} ({us(d[3] - inj[3]):.0f} µs) "
            f"| {f[3] - inj[3]} | {p[3] - f[3]} | {d[3] - p[3]} |"
        )
    lat = [d[3] - i[3] for i, d in zip(fwd_injects, delivers)]
    summary = ""
    if lat:
        summary = (
            f"end-to-end inject→deliver: min {us(min(lat)):.0f} µs, "
            f"median {us(sorted(lat)[len(lat) // 2]):.0f} µs, max {us(max(lat)):.0f} µs "
            f"over {len(lat)} FORWARD frames"
        )
    return rows, summary


def perf_baseline(ev):
    inner_ts = [e[3] for e in kinds(ev, "sent") if e[1] == "eth_inner" and e[3]]
    gaps = [b - a for a, b in zip(inner_ts, inner_ts[1:])]
    if not gaps:
        return "insufficient timestamped inner-side sends"
    return (
        f"inner-side send-to-send spacing: min {us(min(gaps)):.0f} µs, "
        f"max {us(max(gaps)):.0f} µs over {len(gaps)} gaps "
        "(the baseline logs no inject-side timestamps, so end-to-end latency "
        "is not measurable there)"
    )


# ── size ────────────────────────────────────────────────────────────────


def sloc(paths):
    total = 0
    for p in paths:
        in_block = False
        for raw in p.read_text(errors="replace").splitlines():
            line = raw.strip()
            if in_block:
                if "*/" in line:
                    in_block = False
                    line = line.split("*/", 1)[1].strip()
                else:
                    continue
            if line.startswith("/*") and "*/" not in line:
                in_block = True
                continue
            line = re.sub(r"/\*.*?\*/", "", line)
            line = re.sub(r"//.*", "", line).strip()
            if line and not line.startswith(("<!--", "-->")):
                total += 1
    return total


def elf_sizes(size_tool, elfs):
    rows = []
    for elf in elfs:
        out = subprocess.run(
            [size_tool, str(elf)], capture_output=True, text=True, check=True
        ).stdout.splitlines()[1]
        text, data, bss = (int(x) for x in out.split()[:3])
        rows.append((elf.stem, text, data, bss))
    return rows


def find_size_tool():
    import os
    import shutil

    for var in ("LD", "GCC"):
        v = os.environ.get(var)
        if v:
            cand = Path(v).parent / "aarch64-none-elf-size"
            if cand.exists():
                return str(cand)
    return shutil.which("aarch64-none-elf-size") or "size"


# ── report ──────────────────────────────────────────────────────────────


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fic-root", type=Path, required=True)
    ap.add_argument("--baseline", type=Path, required=True)
    ap.add_argument("--fic-log", type=Path, required=True)
    ap.add_argument("--baseline-log", type=Path, required=True)
    ap.add_argument("--fic-build-ms", type=int, required=True)
    ap.add_argument("--baseline-build-ms", type=int, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()

    fic_ev = parse_fic(a.fic_log.read_text(errors="replace"))
    base_ev = parse_baseline(a.baseline_log.read_text(errors="replace"))

    failures = []
    fic_conf, fic_mix = conformance_fic(fic_ev, failures)
    base_conf, base_mix = conformance_baseline(base_ev, failures)
    fic_rows, fic_summary = perf_fic(fic_ev)
    base_perf = perf_baseline(base_ev)

    fic_dir = a.fic_root / "tests/datadiode"
    fic_hand = sorted(
        list(fic_dir.glob("*.fis")) + list(fic_dir.glob("*.fi"))
    ), sorted(list(fic_dir.glob("*.c")) + list(fic_dir.glob("*.h")))
    fic_gen = sorted((fic_dir / "build/gen").glob("*"))
    base_hand = sorted(
        [a.baseline / f for f in ("eth.c", "ddiode.c", "simulate.c")]
        + list((a.baseline / "src").glob("*.c"))
        + list((a.baseline / "include").glob("*.h"))
    )
    base_system = a.baseline / "datadiode.system"

    size_tool = find_size_tool()
    fic_elfs = elf_sizes(
        size_tool,
        [fic_dir / "build" / f"{pd}.elf" for pd in ("eth_outer", "dd", "eth_inner", "simulate")],
    )
    base_elfs = elf_sizes(
        size_tool,
        [a.baseline / "build" / f"{n}.elf" for n in ("eth", "ddiode", "simulate")],
    )

    fic_img = (fic_dir / "datadiode.img").stat().st_size
    base_img = (a.baseline / "build/loader.img").stat().st_size

    model_sloc, driver_sloc = sloc(fic_hand[0]), sloc(fic_hand[1])
    gen_sloc = sloc([p for p in fic_gen if p.suffix in (".c", ".h")])
    base_sloc = sloc(base_hand)
    base_sys_sloc = sloc([base_system])

    r = []
    r.append("# datadiode: fic-generated vs hand-written baseline")
    r.append(f"\n_Generated {date.today()} by experiments/datadiode/run.sh._\n")
    r.append("## Conformance\n")
    r.append(f"Traffic mix (10 seeded injections each; independent seeds): "
             f"fic {fic_mix} · baseline {base_mix}\n")
    r += fic_conf + [""] + base_conf
    r.append("\n## Performance (QEMU, indicative)\n")
    r.append("fic per-FORWARD latency (cntpct ticks; stage deltas in ticks):\n")
    r.append("| # | inject→deliver | →forward | →pass | →deliver |")
    r.append("|---|---|---|---|---|")
    r += fic_rows
    r.append(f"\n{fic_summary}\n")
    r.append(f"baseline: {base_perf}\n")
    r.append("## Code size\n")
    r.append("| bucket | SLOC |")
    r.append("|---|---|")
    r.append(f"| fic: model (.fis + .fi) | {model_sloc} |")
    r.append(f"| fic: hand-written drivers (.c/.h) | {driver_sloc} |")
    r.append(f"| **fic: total hand-authored** | **{model_sloc + driver_sloc}** |")
    r.append(f"| fic: generated C (build/gen) | {gen_sloc} |")
    r.append(f"| baseline: hand-written C (.c/.h) | {base_sloc} |")
    r.append(f"| baseline: hand-written SDF (.system) | {base_sys_sloc} |")
    r.append(f"| **baseline: total hand-authored** | **{base_sloc + base_sys_sloc}** |")
    r.append("\nPer-PD ELF sizes (bytes):\n")
    r.append("| side | PD | text | data | bss |")
    r.append("|---|---|---|---|---|")
    for name, t, d, b in fic_elfs:
        r.append(f"| fic | {name} | {t} | {d} | {b} |")
    for name, t, d, b in base_elfs:
        r.append(f"| baseline | {name} | {t} | {d} | {b} |")
    r.append("\n(baseline's `eth.elf` serves both eth PDs; fic emits one ELF per PD.)\n")
    r.append(f"Image size: fic {fic_img} bytes · baseline {base_img} bytes\n")
    r.append("## Build time (clean)\n")
    r.append(f"- fic end-to-end (parse → passes → codegen → cross-compile → pack): "
             f"{a.fic_build_ms} ms")
    r.append(f"- baseline (`make clean && make build`): {a.baseline_build_ms} ms\n")
    r.append("Scope parity: both timings end at a bootable image — the baseline's "
             "figure includes its Microkit-tool run (hand-written `.system` → "
             "image, ~5 ms), fic's includes the equivalent in-process packing "
             "*plus* the model front-end and C generation (sub-millisecond in "
             "release — see the criterion benches). The remaining gap is "
             "compilation fan-out, not the fic compiler: fic compiles each "
             "driver TU once per importing PD and links one ELF per PD "
             "(17 compiles + 4 links here), while make shares objects and "
             "reuses `eth.elf` for both eth PDs (5 compiles + 3 links). "
             "Per-invocation gcc/ld cost is the same on both sides; object "
             "sharing in fic's compile step would close most of the gap.\n")
    r.append("## Caveats\n")
    r.append("- Seeds differ (the baseline perturbs its PRNG seed with a link "
             "address), so conformance is per-side invariants plus the mix "
             "table — not trace-identical runs.")
    r.append("- QEMU timing is indicative, not hardware-representative.")
    r.append("- The baseline logs no inject-side timestamps; end-to-end latency "
             "is fic-only.")

    a.out.write_text("\n".join(r) + "\n")
    print(f"wrote {a.out}")
    if failures:
        print("CONFORMANCE FAILURES:", *failures, sep="\n- ", file=sys.stderr)
        return 1
    print("all conformance invariants hold")
    return 0


if __name__ == "__main__":
    sys.exit(main())
