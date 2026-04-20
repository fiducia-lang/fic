Closes #

## Summary

<!-- 1–5 bullet points describing what changed and why -->

-

## Type of change

<!-- Add the appropriate tag to the PR title: [major], [minor], or nothing for patch -->

- [ ] `[major]` — breaking changes, API redesign (`0.x.x` → `1.0.0`)
- [ ] `[minor]` — new features, backward-compatible additions (`0.1.x` → `0.2.0`)
- [ ] No tag — bug fixes, small improvements, documentation (`0.1.0` → `0.1.1`)

## Notes for reviewer

<!-- Highlight areas that need close attention, design decisions made, or anything you are unsure about -->

## Performance Regression (Will be completed by CI action, but feel free to run locally)

<!-- Delete this section for trivial changes -->

Build time (`cargo build --release --timings`, clean build):

| | main | this PR |
| ---- | ---- | ------- |
| Build time | | |

Runtime benchmarks:

```bash
# On main
git stash && git checkout main && cargo bench -- --save-baseline main
# On this branch
git checkout - && git stash pop && cargo bench -- --baseline main
```

| Checkpoint | Bench name                          | main (time / heap) | this PR (time / heap) |
| ---------- | ----------------------------------- | ------------------ | --------------------- |
| parse      | `checkpoint: rawast (datadiode)`    |                    |                       |
| validate   | `checkpoint: ast (datadiode)`       |                    |                       |
| typecheck  | `checkpoint: typecheck (datadiode)` |                    |                       |
| image      | `checkpoint: img (datadiode)`       |                    |                       |

## Test plan

Nix (recommended):
- [ ] `nix flake check -L` passes

Local machine:
- [ ] Unit tests pass (`cargo test --lib`)
- [ ] Integration tests pass (`cargo test --test '*'`)
- [ ] Doc-tests pass (`cargo test --doc`)
- [ ] `cargo clippy -- -D warnings` — zero warnings
- [ ] `cargo fmt --check` — no formatting issues
