Closes #

## Summary
<!-- 1-5 bullet points describing what changed and why -->

-

## Type of change
<!-- Add the appropriate tag to the PR title: [major], [minor], or nothing for patch -->

- [ ] `[major]` — breaking changes, API redesign
- [ ] `[minor]` — new features, backward-compatible additions
- [ ] No tag (patch) — bug fixes, small improvements, documentation

## Performance Regression
<!-- Run cargo bench against main and this branch. Delete this section for trivial changes. -->

```bash
# On main
git stash && git checkout main && cargo bench -- --save-baseline main
# On this branch
git checkout - && git stash pop && cargo bench -- --baseline main
```

| Checkpoint | Emit     | main (time / heap) | this PR (time / heap) |
| ---------- | -------- | ------------------ | --------------------- |
| parse      | `rawast` |                    |                       |
| validate   | `ast`    |                    |                       |
| image      | `img`    |                    |                       |

## Notes for reviewer
<!-- Highlight areas that need close attention, design decisions made, or anything you're unsure about -->

## Test plan

Nix (recommended):
- [ ] `nix flake check -L` passes

Local machine:
- [ ] Unit tests pass (`cargo test --lib`)
- [ ] Integration tests pass (`cargo test --test '*'`)
- [ ] Doc-tests pass (`cargo test --doc`)
- [ ] `cargo clippy -- -D warnings` — zero warnings
- [ ] `cargo fmt --check` — no formatting issues
