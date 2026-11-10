# fic metrics history

One row per released **minor series** (`x.y`) — a patch release (`x.y.z`, `z > 0`) updates that series' row in place rather than adding a new one — recorded automatically by `.github/workflows/benchmark.yml` (record mode) right after each version-bump tag push. Timings are `qemu_virt_aarch64`/debug on the `datadiode` fixture, on `ubuntu-latest` GitHub-hosted runners — expect noise (clean release build alone has been observed to swing several seconds run-to-run on shared runners with no code changes). SLOC excludes comments, blank lines, and `#[cfg(test)]` modules — see the `bucket_sloc()` step in `benchmark.yml`.

Each checkpoint column is one IR on the way to an image (`ast` → the AST, `rast` → the resolved AST, `tast` → the typed AST, `ccfg` → the Ccfg) or the image itself (`gen_img`), as `SLOC/time/heap` (`gen_img`: `SLOC/time/size`). The alternate emit targets (`emit_dot`/`emit_xta`) are side branches off that path and aren't broken out; their SLOC is still reflected in the total (`Build(s)/SLOC` column) but not in any checkpoint column. Bucket-file paths: `ast` = `src/ast`, `src/parser`; `rast` = `src/rast`; `tast` = `src/tast`, `src/ty`; `ccfg` = `src/ccfg`, `src/wfcheck`, `src/middle.rs`; `gen_img` = `src/c_backend`, `src/microkit`. The `ccfg` time is the front end and the middle end: the Ccfg built and the well-formedness checks run. Up to v2.59, `ast` also counted `src/platform.rs`, `tast` the absent `src/eval` and `src/pass`, `ccfg` only `src/ccfg` and its time no well-formedness check, and `gen_img` counted `src/image.rs` and `src/microkit.rs` in place of `src/microkit`. From v2.43, `ast` is the column recorded as `parse` up to v2.42 (same bucket) and `tast` the one recorded as `typecheck` (its bucket was `src/pass`, `src/eval`, `src/ty`); `ccfg` is new; the `load` checkpoint (the foreign readers, `imports` up to v2.42) folds into `ast`, time and heap summed, as before. Up to v2.42 the `rast` column was `resolve` (→ `SymbolTable`; SLOC of `src/symtab`, `src/pass/symtab.rs`, `src/pass/resolve.rs`, `src/pass/const_eval.rs`, `src/eval`; no time/heap), and `typecheck` was `src/pass/infoflow.rs`, `src/pass/welltyped.rs`, `src/pass/layout.rs`. From v2.28, `gen_img`'s time is the median wall time of `fire build demo/datadiode` (the whole command, image and UPPAAL model) rather than criterion's in-process slope. Its last cell was `—` from v2.28; from the next release it is the size of `datadiode.img` (`size`, not a heap peak). Up to v2.27 it was the build's peak heap.

Backfilled rows (pre-v2.7.5) were originally recorded via a one-off backfill (benchmarks only for the last tag of each 2.x minor series, with the era's checkpoint names remapped: `rawast`→parse, `img`→gen_img; other tags carry Date + SLOC only). `gen_img` is `—` wherever the datadiode fixture predates the #239 rework that made images buildable. Total SLOC for v0.5.0–v1.2.0 counts `fic/src/` (pre-lift layout); v0.2.x–v0.3.0 are the Python/ANTLR era (`—`). Per-checkpoint SLOC sub-values are `—` for any tag that predates the current file layout for that bucket (e.g. `typecheck` lived in a single flat `src/typecheck.rs` before v1.10.x, so it shows `—` rather than a misleading `0`) — computed locally via `git show`/`scc` against each tag.

| Version | Date | Build(s)/SLOC | ast (SLOC/time/heap) | rast (SLOC/time/heap) | tast (SLOC/time/heap) | ccfg (SLOC/time/heap) | gen_img (SLOC/time/size) |
|---|---|---|---|---|---|---|---|
| v0.2.1 | 2025-10-14 | — / — | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v0.3.0 | 2025-10-21 | — / — | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v0.5.0 | 2026-02-12 | — / 2050 | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v0.6.2 | 2026-02-13 | — / 1994 | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v1.0.0 | 2026-02-13 | — / 1994 | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v1.1.1 | 2026-03-19 | — / 2597 | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v1.2.0 | 2026-04-09 | — / 2775 | — / — / — | — / — / — | — / — / — | — / — / — | — / — / — |
| v1.3.6 | 2026-04-15 | — / 3812 | 1209 / — / — | — / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.4.1 | 2026-04-15 | — / 3812 | 1209 / — / — | — / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.5.0 | 2026-05-03 | — / 3993 | 1386 / — / — | 3 / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.6.1 | 2026-05-06 | — / 4077 | 1470 / — / — | 3 / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.7.1 | 2026-05-11 | — / 4170 | 1563 / — / — | 3 / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.8.6 | 2026-06-02 | — / 4863 | 1577 / — / — | 3 / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.9.1 | 2026-06-03 | — / 4858 | 1569 / — / — | 3 / — / — | — / — / — | — / — / — | 357 / — / — |
| v1.10.2 | 2026-06-03 | — / 4216 | 1515 / — / — | 74 / — / — | 141 / — / — | — / — / — | 619 / — / — |
| v1.11.1 | 2026-06-11 | — / 4673 | 1518 / — / — | 74 / — / — | 141 / — / — | — / — / — | 619 / — / — |
| v1.12.4 | 2026-06-12 | — / 4255 | 1518 / — / — | 74 / — / — | 141 / — / — | — / — / — | 619 / — / — |
| v1.13.0 | 2026-06-12 | — / 4447 | 1671 / — / — | 74 / — / — | 141 / — / — | — / — / — | 619 / — / — |
| v1.14.0 | 2026-06-12 | — / 4423 | 1658 / — / — | 74 / — / — | 141 / — / — | — / — / — | 619 / — / — |
| v1.15.0 | 2026-06-23 | — / 4411 | 1639 / — / — | 75 / — / — | 141 / — / — | — / — / — | 619 / — / — |
| v2.0.1 | 2026-06-29 | 125 / 4304 | 1591 / 63.867 µs / 4.1 KB | 38 / — / — | 141 / 119.08 µs / 13.7 KB | — / — / — | 613 / 564.04 ms / 10182.1 KB |
| v2.1.0 | 2026-06-29 | 128 / 4305 | 1592 / 67.609 µs / 5.3 KB | 38 / — / — | 141 / 122.23 µs / 15.3 KB | — / — / — | 613 / 556.53 ms / 10183.2 KB |
| v2.2.0 | 2026-06-29 | 127 / 4906 | 1769 / 78.509 µs / 5.3 KB | 434 / — / — | 141 / 135.88 µs / 17.0 KB | — / — / — | 613 / 552.54 ms / 10184.7 KB |
| v2.3.0 | 2026-06-30 | 120 / 5914 | 1774 / — / — | 434 / — / — | 141 / — / — | — / — / — | 1543 / — / — |
| v2.4.0 | 2026-07-01 | 129 / 5962 | 1774 / — / — | 434 / — / — | 141 / — / — | — / — / — | 1566 / — / — |
| v2.5.2 | 2026-07-02 | 133 / 6023 | 1858 / 89.844 µs / 5.6 KB | 434 / — / — | 141 / 151.60 µs / 20.5 KB | — / — / — | 1540 / — / — |
| v2.6.1 | 2026-07-02 | 129 / 6055 | 1890 / 100.38 µs / 5.6 KB | 434 / — / — | 141 / 163.11 µs / 20.5 KB | — / — / — | 1540 / — / — |
| v2.7.5 | 2026-07-07 | 57 / 6262 | 2040 / 93.822 µs / 5.6 KB | 581 / — / — | 136 / 162.74 µs / 21.5 KB | — / — / — | 1533 / — / — |
| v2.8.2 | 2026-07-08 | 56 / 6255 | 2040 / 100.10 µs / 5.6 KB | 584 / — / — | 344 / 169.44 µs / 22.8 KB | — / — / — | 1610 / — / — |
| v2.9.0 | 2026-07-08 | 56 / 6396 | 2059 / 94.228 µs / 5.6 KB | 672 / — / — | 344 / 162.25 µs / 22.9 KB | — / — / — | 1644 / — / — |
| v2.10.0 | 2026-07-08 | 60 / 6443 | 2059 / 91.582 µs / 5.6 KB | 672 / — / — | 344 / 160.65 µs / 22.9 KB | — / — / — | 1691 / — / — |
| v2.11.0 | 2026-07-08 | 58 / 6577 | 2059 / 94.074 µs / 5.6 KB | 672 / — / — | 397 / 161.84 µs / 22.9 KB | — / — / — | 1752 / — / — |
| v2.12.0 | 2026-07-08 | 56 / 6578 | 2059 / 205.41 µs / 16.6 KB | 672 / — / — | 397 / 292.49 µs / 43.3 KB | — / — / — | 1768 / 1.0525 s / 10188.2 KB |
| v2.12.1 | 2026-07-08 | 57 / 6578 | 2059 / 207.04 µs / 16.6 KB | 672 / — / — | 397 / 297.16 µs / 43.3 KB | — / — / — | 1768 / 1.0702 s / 10188.2 KB |
| v2.12.2 | 2026-07-08 | 52 / 6578 | 2059 / 197.12 µs / 16.5 KB | 672 / — / — | 397 / 291.93 µs / 44.3 KB | — / — / — | 1768 / 1.1349 s / 10197.5 KB |
| v2.13.0 | 2026-07-08 | 43 / 6578 | 2059 / 184.32 µs / 16.5 KB | 672 / — / — | 397 / 252.68 µs / 44.3 KB | — / — / — | 1768 / 944.89 ms / 10197.5 KB |
| v2.14.0 | 2026-07-08 | 57 / 6578 | 2059 / 215.98 µs / 16.5 KB | 672 / — / — | 397 / 311.79 µs / 44.3 KB | — / — / — | 1768 / 1.2333 s / 10197.5 KB |
| v2.15.15 | 2026-08-26 | 61 / 6529 | 2046 / 145.68 µs / 12.4 KB | 674 / — / — | 397 / 214.44 µs / 35.9 KB | — / — / — | 1843 / 641.62 ms / 10145.0 KB |
| v2.16.7 | 2026-09-15 | 47 / 6656 | 2054 / 128.48 µs / 12.4 KB | 674 / — / — | 397 / 173.45 µs / 35.9 KB | — / — / — | 1905 / 510.46 ms / 10711.7 KB |
| v2.17.0 | 2026-09-23 | 60 / 6914 | 2058 / 148.59 µs / 12.5 KB | 674 / — / — | 397 / 220.84 µs / 36.1 KB | — / — / — | 1905 / 655.68 ms / 10711.9 KB |
| v2.18.0 | 2026-09-24 | 59 / 6923 | 2058 / 148.83 µs / 12.5 KB | 934 / — / — | 384 / 216.90 µs / 37.2 KB | — / — / — | 1907 / 636.73 ms / 10714.2 KB |
| v2.19.0 | 2026-09-28 | 55 / 7537 | 2464 / 11.31 ms / 44.4 KB | 1091 / — / — | 384 / 189.63 µs / 43.5 KB | — / — / — | 1914 / 582.77 ms / 10720.6 KB |
| v2.20.0 | 2026-09-28 | 59 / 7911 | 2464 / 10.65 ms / 44.4 KB | 1135 / — / — | 384 / 159.03 µs / 43.5 KB | — / — / — | 1914 / 468.02 ms / 10720.6 KB |
| v2.22.0 | 2026-09-28 | 73 / 8096 | 2486 / 13.28 ms / 44.9 KB | 1233 / — / — | 384 / 184.47 µs / 44.8 KB | — / — / — | 1918 / 636.81 ms / 10721.8 KB |
| v2.23.1 | 2026-09-28 | 76 / 8521 | 2486 / 13.07 ms / 44.9 KB | 1233 / — / — | 518 / 192.31 µs / 44.8 KB | — / — / — | 1918 / 618.26 ms / 10721.8 KB |
| v2.24.0 | 2026-09-28 | 74 / 8471 | 2486 / 16.74 ms / 44.9 KB | 1233 / — / — | 518 / 251.30 µs / 44.8 KB | — / — / — | 1918 / 699.73 ms / 10721.8 KB |
| v2.25.0 | 2026-09-28 | 76 / 8261 | 2486 / 15.40 ms / 44.9 KB | 1233 / — / — | 589 / 237.30 µs / 44.8 KB | — / — / — | 1625 / 741.17 ms / 10745.6 KB |
| v2.26.0 | 2026-09-29 | 69 / 9591 | 2486 / 14.77 ms / 44.9 KB | 1233 / — / — | 589 / 246.64 µs / 44.8 KB | — / — / — | 1625 / 665.84 ms / 10745.6 KB |
| v2.27.0 | 2026-10-01 | 71 / 9799 | 2164 / 14.60 ms / 44.9 KB | 1235 / — / — | 589 / 234.93 µs / 44.8 KB | — / — / — | 1845 / 686.40 ms / 10745.6 KB |
| v2.28.1 | 2026-10-01 | 61 / 9893 | 2164 / 13.07 ms / 44.9 KB | 1235 / — / — | 589 / 191.67 µs / 44.8 KB | — / — / — | 1903 / 730.00 ms / — |
| v2.29.1 | 2026-10-01 | 76 / 9893 | 2164 / 16.48 ms / 44.9 KB | 1235 / — / — | 589 / 236.72 µs / 44.8 KB | — / — / — | 1903 / 830.00 ms / — |
| v2.30.1 | 2026-10-06 | 73 / 10559 | 2164 / 14.55 ms / 44.9 KB | 1235 / — / — | 589 / 231.27 µs / 44.8 KB | — / — / — | 1903 / 760.00 ms / — |
| v2.31.0 | 2026-10-06 | 74 / 10761 | 2164 / 14.83 ms / 44.9 KB | 1235 / — / — | 589 / 234.18 µs / 44.8 KB | — / — / — | 1903 / 760.00 ms / — |
| v2.32.0 | 2026-10-06 | 74 / 10771 | 2164 / 12.61 ms / 44.9 KB | 1235 / — / — | 589 / 177.43 µs / 44.8 KB | — / — / — | 1903 / 660.00 ms / — |
| v2.33.0 | 2026-10-07 | 47 / 10819 | 2164 / 10.02 ms / 44.9 KB | 1235 / — / — | 589 / 143.40 µs / 44.8 KB | — / — / — | 1903 / 480.00 ms / — |
| v2.34.0 | 2026-10-07 | 57 / 11317 | 2164 / 10.16 ms / 44.9 KB | 1235 / — / — | 589 / 145.39 µs / 44.8 KB | — / — / — | 1903 / 460.00 ms / — |
| v2.35.0 | 2026-10-07 | 44 / 11306 | 2164 / 9.33 ms / 44.9 KB | 1235 / — / — | 589 / 136.84 µs / 44.8 KB | — / — / — | 1903 / 430.00 ms / — |
| v2.36.0 | 2026-10-07 | 90 / 11175 | 2164 / 12.52 ms / 44.9 KB | 1235 / — / — | 589 / 192.51 µs / 44.8 KB | — / — / — | 1903 / 650.00 ms / — |
| v2.37.0 | 2026-10-07 | 83 / 11175 | 2164 / 14.05 ms / 44.9 KB | 1235 / — / — | 589 / 231.83 µs / 44.8 KB | — / — / — | 1903 / 710.00 ms / — |
| v2.38.8 | 2026-10-08 | 58 / 11562 | 2169 / 9.63 ms / 45.3 KB | 1235 / — / — | 589 / 141.09 µs / 45.6 KB | — / — / — | 1903 / 450.00 ms / — |
| v2.39.0 | 2026-10-08 | 87 / 11642 | 2169 / 14.84 ms / 45.3 KB | 1258 / — / — | 589 / 246.26 µs / 45.6 KB | — / — / — | 1942 / 750.00 ms / — |
| v2.40.18 | 2026-10-10 | 90 / 11648 | 2227 / 14.72 ms / 45.3 KB | 1258 / — / — | 589 / 227.29 µs / 45.6 KB | — / — / — | 1623 / 790.00 ms / — |
| v2.41.0 | 2026-10-10 | 64 / 11854 | 2227 / 10.32 ms / 45.3 KB | 1258 / — / — | 589 / 147.29 µs / 45.6 KB | — / — / — | 1623 / 510.00 ms / — |
| v2.42.11 | 2026-11-06 | 70 / 13838 | 2202 / 9.16 ms / 54.2 KB | 1840 / 226.12 µs / 88.2 KB | 2606 / 248.45 µs / 92.5 KB | 316 / 260.39 µs / 108.0 KB | 1637 / 450.00 ms / 2.7 MB |
| v2.53.4 | 2026-11-06 | 102 / 13838 | 2202 / 14.11 ms / 54.2 KB | 1840 / 360.41 µs / 88.2 KB | 2606 / 408.08 µs / 92.5 KB | 316 / 435.20 µs / 108.0 KB | 1637 / 660.00 ms / 2.7 MB |
| v2.54.0 | 2026-11-06 | 78 / 13938 | 2202 / 11.04 ms / 54.2 KB | 1840 / 293.85 µs / 88.2 KB | 2606 / 330.45 µs / 92.5 KB | 316 / 350.91 µs / 108.0 KB | 1637 / 600.00 ms / 2.7 MB |
| v2.55.0 | 2026-11-06 | 77 / 13956 | 2220 / 11.22 ms / 54.2 KB | 1840 / 286.63 µs / 88.2 KB | 2606 / 320.93 µs / 92.5 KB | 316 / 341.44 µs / 108.0 KB | 1637 / 570.00 ms / 2.7 MB |
| v2.56.0 | 2026-11-07 | 103 / 14039 | 2220 / 14.19 ms / 54.2 KB | 1840 / 404.83 µs / 88.2 KB | 2606 / 406.90 µs / 92.5 KB | 316 / 430.33 µs / 108.0 KB | 1637 / 660.00 ms / 2.7 MB |
| v2.57.0 | 2026-11-07 | 77 / 14537 | 2220 / 11.21 ms / 54.2 KB | 1840 / 294.08 µs / 88.2 KB | 3141 / 330.04 µs / 92.5 KB | 261 / 351.04 µs / 108.0 KB | 1637 / 520.00 ms / 2.7 MB |
| v2.58.1 | 2026-11-07 | 100 / 14520 | 2220 / 13.98 ms / 54.2 KB | 1902 / 361.32 µs / 91.3 KB | 2380 / 419.87 µs / 99.6 KB | 243 / 439.28 µs / 113.6 KB | 1637 / 640.00 ms / 2.7 MB |
| v2.59.0 | 2026-11-07 | 114 / 14478 | 2220 / 15.19 ms / 54.2 KB | 1902 / 281.00 µs / 91.3 KB | 2343 / 338.73 µs / 99.6 KB | 259 / 359.64 µs / 113.6 KB | 1637 / 620.00 ms / 2.7 MB |
| v2.60.1 | 2026-11-10 | 106 / 14465 | 2208 / 15.96 ms / 54.2 KB | 1902 / 363.66 µs / 91.3 KB | 2343 / 422.75 µs / 99.6 KB | 939 / 515.65 µs / 117.4 KB | 1645 / 680.00 ms / 2.7 MB |
| v2.61.0 | 2026-11-10 | 81 / 14553 | 2208 / 11.14 ms / 54.2 KB | 1902 / 292.32 µs / 91.3 KB | 2343 / 336.65 µs / 99.6 KB | 1027 / 408.79 µs / 117.5 KB | 1645 / 550.00 ms / 2.7 MB |
| v2.62.5 | 2026-11-10 | 110 / 14747 | 2208 / 9.50 ms / 54.2 KB | 1902 / 252.00 µs / 77.3 KB | 2343 / 316.26 µs / 85.9 KB | 1030 / 378.94 µs / 101.5 KB | 1836 / 670.00 ms / 2.7 MB |
| v2.63.0 | 2026-11-10 | 80 / 14747 | 2208 / 8.43 ms / 54.2 KB | 1902 / 262.26 µs / 77.3 KB | 2343 / 302.40 µs / 85.9 KB | 1030 / 358.08 µs / 101.5 KB | 1836 / 600.00 ms / 2.7 MB |
| v2.64.0 | 2026-11-10 | 105 / 14764 | 2208 / 9.20 ms / 54.2 KB | 1902 / 258.84 µs / 77.3 KB | 2343 / 289.51 µs / 85.9 KB | 1030 / 365.48 µs / 101.5 KB | 1845 / 660.00 ms / 2.7 MB |
