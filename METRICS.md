# fic metrics history

One row per released **minor series** (`x.y`) — a patch release (`x.y.z`, `z > 0`) updates that series' row in place rather than adding a new one — recorded automatically by `.github/workflows/benchmark.yml` (record mode) right after each version-bump tag push. Timings are `qemu_virt_aarch64`/debug on the `datadiode` fixture, on `ubuntu-latest` GitHub-hosted runners — expect noise (clean release build alone has been observed to swing several seconds run-to-run on shared runners with no code changes). SLOC excludes comments, blank lines, and `#[cfg(test)]` modules — see the sed+scc step in this workflow.

Backfilled rows (pre-v2.7.5) were recorded by `.github/workflows/metrics-backfill.yml` on `ubuntu-latest`: benchmarks only for the last tag of each 2.x minor series, with the era's checkpoint names remapped (`rawast`→parse, `img`→gen_img); other tags carry Date + SLOC only. gen_img is `—` wherever the datadiode fixture predates the #239 rework that made images buildable. SLOC for v0.5.0–v1.2.0 counts `fic/src/` (pre-lift layout); v0.2.x–v0.3.0 are the Python/ANTLR era (`—`).

| Version | Date | Build (s) | SLOC | parse time | typecheck time | gen_img time | parse heap | typecheck heap | gen_img heap |
|---|---|---|---|---|---|---|---|---|---|
| v0.2.1 | 2025-10-14 | — | — | — | — | — | — | — | — |
| v0.3.0 | 2025-10-21 | — | — | — | — | — | — | — | — |
| v0.5.0 | 2026-02-12 | — | 2050 | — | — | — | — | — | — |
| v0.6.2 | 2026-02-13 | — | 1994 | — | — | — | — | — | — |
| v1.0.0 | 2026-02-13 | — | 1994 | — | — | — | — | — | — |
| v1.1.1 | 2026-03-19 | — | 2597 | — | — | — | — | — | — |
| v1.2.0 | 2026-04-09 | — | 2775 | — | — | — | — | — | — |
| v1.3.6 | 2026-04-15 | — | 3812 | — | — | — | — | — | — |
| v1.4.1 | 2026-04-15 | — | 3812 | — | — | — | — | — | — |
| v1.5.0 | 2026-05-03 | — | 3993 | — | — | — | — | — | — |
| v1.6.1 | 2026-05-06 | — | 4077 | — | — | — | — | — | — |
| v1.7.1 | 2026-05-11 | — | 4170 | — | — | — | — | — | — |
| v1.8.6 | 2026-06-02 | — | 4863 | — | — | — | — | — | — |
| v1.9.1 | 2026-06-03 | — | 4858 | — | — | — | — | — | — |
| v1.10.2 | 2026-06-03 | — | 4216 | — | — | — | — | — | — |
| v1.11.1 | 2026-06-11 | — | 4673 | — | — | — | — | — | — |
| v1.12.4 | 2026-06-12 | — | 4255 | — | — | — | — | — | — |
| v1.13.0 | 2026-06-12 | — | 4447 | — | — | — | — | — | — |
| v1.14.0 | 2026-06-12 | — | 4423 | — | — | — | — | — | — |
| v1.15.0 | 2026-06-23 | — | 4411 | — | — | — | — | — | — |
| v2.0.1 | 2026-06-29 | 125 | 4304 | 63.867 µs | 119.08 µs | 564.04 ms | 4.1 KB | 13.7 KB | 10182.1 KB |
| v2.1.0 | 2026-06-29 | 128 | 4305 | 67.609 µs | 122.23 µs | 556.53 ms | 5.3 KB | 15.3 KB | 10183.2 KB |
| v2.2.0 | 2026-06-29 | 127 | 4906 | 78.509 µs | 135.88 µs | 552.54 ms | 5.3 KB | 17.0 KB | 10184.7 KB |
| v2.3.0 | 2026-06-30 | 120 | 5914 | — | — | — | — | — | — |
| v2.4.0 | 2026-07-01 | 129 | 5962 | — | — | — | — | — | — |
| v2.5.2 | 2026-07-02 | 133 | 6023 | 89.844 µs | 151.60 µs | — | 5.6 KB | 20.5 KB | — |
| v2.6.1 | 2026-07-02 | 129 | 6055 | 100.38 µs | 163.11 µs | — | 5.6 KB | 20.5 KB | — |
| v2.7.5 | 2026-07-07 | 57 | 6262 | 93.822 µs | 162.74 µs | — | 5.6 KB | 21.5 KB | — |
| v2.8.2 | 2026-07-08 | 56 | 6255 | 100.10 µs | 169.44 µs | — | 5.6 KB | 22.8 KB | — |
| v2.9.0 | 2026-07-08 | 56 | 6396 | 94.228 µs | 162.25 µs | — | 5.6 KB | 22.9 KB | — |
| v2.10.0 | 2026-07-08 | 60 | 6443 | 91.582 µs | 160.65 µs | — | 5.6 KB | 22.9 KB | — |
| v2.11.0 | 2026-07-08 | 58 | 6577 | 94.074 µs | 161.84 µs | — | 5.6 KB | 22.9 KB | — |
| v2.12.0 | 2026-07-08 | 56 | 6578 | 205.41 µs | 292.49 µs | 1.0525 s | 16.6 KB | 43.3 KB | 10188.2 KB |
| v2.12.1 | 2026-07-08 | 57 | 6578 | 207.04 µs | 297.16 µs | 1.0702 s | 16.6 KB | 43.3 KB | 10188.2 KB |
| v2.12.2 | 2026-07-08 | 52 | 6578 | 197.12 µs | 291.93 µs | 1.1349 s | 16.5 KB | 44.3 KB | 10197.5 KB |
| v2.13.0 | 2026-07-08 | 43 | 6578 | 184.32 µs | 252.68 µs | 944.89 ms | 16.5 KB | 44.3 KB | 10197.5 KB |
| v2.14.0 | 2026-07-08 | 57 | 6578 | 215.98 µs | 311.79 µs | 1.2333 s | 16.5 KB | 44.3 KB | 10197.5 KB |
| v2.15.10 | 2026-07-09 | 57 | 6540 | 146.25 µs | 214.23 µs | 611.51 ms | 11.3 KB | 33.2 KB | 10142.3 KB |
