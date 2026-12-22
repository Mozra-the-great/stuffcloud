### Changed
- Changelog entries are fragments: a pull request adds `changelog.d/<branch>.md` and no longer edits `CHANGELOG.md`, so a merge
  does not leave the other open pull requests in conflict. `scripts/ci/changelog.py` checks them in `repo-checks` (every fragment
  parses, a pull request brings one and leaves `CHANGELOG.md` alone) and folds them into `[Unreleased]` at a release;
  `collect --dry-run` prints what is unreleased. Format and rules: `changelog.d/README.md`. (#335)
