# Contributing to Fiducia

## Pull Request Guidelines

### Version Bumping

When creating a PR, add a prefix to your PR title to control version bumping:

- **Patch bump (default)**: `"Fix typo in README"` → 0.1.0 → 0.1.1
  - Bug fixes
  - Documentation updates
  - Minor improvements

- **Minor bump**: `"[minor] Add new validation rule"` → 0.1.0 → 0.2.0
  - New features
  - Non-breaking API additions

- **Major bump**: `"[major] Redesign channel API"` → 0.1.0 → 1.0.0
  - Breaking changes
  - Major redesigns
  - Incompatible API changes

### Workflow

1. Create a feature branch from `main`
2. Make your changes
3. Create a PR with appropriate title prefix
4. After review and merge, the version will be automatically bumped
5. A new git tag will be created (e.g., `v0.1.1`)

### Troubleshooting

**If the version bump workflow fails:**

1. Check the Actions tab in GitHub for error details
2. Ensure GitHub Actions has write permissions (see README)
3. Check that `.bumpversion.cfg` exists and is correct
4. Manually bump if needed: `make version-patch` and push

**If you need to skip version bump:**

Currently, every PR merge will bump the version. If you need to make changes without bumping (e.g., documentation-only changes), you can:
- Make changes directly to `main` (not recommended)
- Or manually revert the version bump commit after merge
