Closes #

## Summary

<!-- 1–5 bullet points describing what changed and why -->

-

## Type of change

<!-- Add the appropriate tag to the PR title: [major], [minor], or nothing for patch -->

- [ ] `[major]` — breaking changes, API redesign (`x.y.z` → `(x+1).0.0`)
- [ ] `[minor]` — new features, backward-compatible additions (`x.y.z` → `x.(y+1).0`)
- [ ] No tag — bug fixes, small improvements, documentation (`x.y.z` → `x.y.(z+1)`)

## Notes for reviewer

<!-- Highlight areas that need close attention, design decisions made, or anything you are unsure about -->

## Test plan

Nix (recommended):
- [ ] `nix flake check -L` passes

Local machine:
- [ ] Unit tests pass (`cargo test --lib`)
- [ ] Integration tests pass (`cargo test --test '*'`)
- [ ] Doc-tests pass (`cargo test --doc`)
- [ ] `fire`'s and `benchmark`'s tests pass (`cargo build && cargo test -p fire -p benchmark`)
- [ ] `cargo clippy -p fic -p fire -p benchmark --all-targets -- -D warnings` — zero warnings
- [ ] `cargo fmt --check` — no formatting issues
