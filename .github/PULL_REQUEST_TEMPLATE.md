## Summary
<!-- 1-5 bullet points describing what changed and why -->

-

## Performance
<!-- Compile times and runtime benchmarks. Delete this section for trivial changes. -->

Compile times (macOS, Apple Silicon):
| Build type | Time |
|------------|------|
| Clean release build | |
| Incremental release (single file touch) | |
| `cargo test` (build + run) | |

Runtime benchmarks (`cargo bench`, `tests/datadiode/`):
| Stage | Time | Peak heap |
|-------|------|-----------|
| parse .fis | | |
| parse .fi (3 files) | | |
| validate | | |
| typecheck | | |
| lower | | |

## Test plan
<!-- Check off items that apply -->

- [ ] Unit tests pass
- [ ] Integration tests pass
- [ ] Doc-tests pass
- [ ] `cargo clippy` — zero warnings
- [ ] Manual smoke test (describe below)

## Type of change
<!-- Add the appropriate tag to the PR title: [major], [minor], or nothing for patch -->

- [ ] `[major]` — breaking changes, API redesign
- [ ] `[minor]` — new features, backward-compatible additions
- [ ] No tag (patch) — bug fixes, small improvements, documentation
