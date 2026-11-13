---
name: pr
description: Implement a fic issue end-to-end and open a PR, following the project's Explore→Plan→Build→Verify→Deliver workflow, stacked-PR conventions, and CI gate. Use when the user asks to "implement #N as a PR", "/pr #N", or to ship an issue.
---

# /pr — implement an issue as a reviewable PR

Drives one issue from code to an open PR using the conventions in `CLAUDE.md`.
The argument is an issue number (or a short task description if no issue exists).

## 1. Explore
- `gh issue view <N>` — read the requirements in full.
- Explore the relevant files/patterns (parser/, pass/, emit/, …). For external
  knowledge (library APIs), use a subagent.
- If anything about scope or approach is ambiguous, surface it and **wait** —
  do not assume an open idea is a committed decision.

## 2. Branch
- `git branch --show-current`. If on `main`, **branch first** — never commit to
  a shared `main` working tree.
- Stacked work: branch off the parent feature branch, not `main`. Apply the
  **lazy ripple** rule — only rebase a descendant when its review starts or its
  base merges (see memory `feedback_merge_style`).

## 3. Build
- Make minimal, targeted changes: parser, tests, fixtures, docs.
- **Commit after each logical step** (one discrete change per commit), small and
  reviewable. End every commit message with the Co-Authored-By trailer.
- Follow code preferences: `use` imports never fully-qualified; winnow `seq!`;
  `cut_err` after disambiguation; each parser submodule's entry is `pub fn parse`.

## 4. Verify & Document
- `cargo test` — show the user **only** failures.
- `cargo bench` if performance could move; report time/heap regressions.
- Update `README.md`, `CONTRIBUTING.md`, `CHEATSHEET.md`, and the manual/book for
  any new or changed CLI flags, usage, or project structure.

## 5. Deliver
- CI gate, all three must pass locally:
  `cargo test` · `cargo clippy -- -D warnings` · `cargo fmt --check`.
- `gh pr create` using `.github/PULL_REQUEST_TEMPLATE.md`.
  - **First line of the PR body** (attribution): `Drafted by <agent>; reviewed and submitted by @<submitter>`, with the submitter's GitHub handle (see memory `feedback_pr_agent_attribution`).
  - Title version tag: `[minor]` for new features/backward-compatible additions,
    no tag for fixes/docs. **Never `[major]`** until the POC milestone.
  - `Closes #<N>`.
- For a **stacked** PR, set `--base <parent-branch>` (not `main`).

## Merge-time follow-up (when the user merges, not before)
- **Rebase and merge** for any PR with descendants — squash is disabled and
  breaks stacked branches.
- **Retarget the child PR's base to `main` BEFORE deleting** the merged branch
  (`gh pr edit <child> --base main`), then delete local + remote branch, then
  rebase the next descendant. Skipping the retarget auto-closes the child PR.

## Notes
- Don't push or merge unless asked; push freely to remote **feature** branches.
- Recurring CI failure points to check first: WF2 cycle detection and
  constructor/setvar symbol-name mismatches.
