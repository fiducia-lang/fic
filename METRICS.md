# fic metrics history

One row per released version, recorded automatically by `.github/workflows/benchmark.yml` (record mode) right after each version-bump tag push. Timings are `qemu_virt_aarch64`/debug on the `datadiode` fixture, on `ubuntu-latest` GitHub-hosted runners — expect noise (clean release build alone has been observed to swing several seconds run-to-run on shared runners with no code changes). SLOC excludes comments, blank lines, and `#[cfg(test)]` modules — see the sed+scc step in this workflow.

| Version | Date | Build (s) | SLOC | parse time | typecheck time | gen_img time | parse heap | typecheck heap | gen_img heap |
|---|---|---|---|---|---|---|---|---|---|
| v2.7.5 | 2026-07-07 | 57 | 6262 | 93.822 µs | 162.74 µs | — | 5.6 KB | 21.5 KB | — |
| v2.8.0 | 2026-07-07 | 59 | 6255 | 90.218 µs | 161.83 µs | — | 5.6 KB | 22.8 KB | — |
