### Changed
- The structure of the repository is described in `docs/structure/`: an overview and one file per area with one entry per
  module, in place of a section of `CLAUDE.md` with very long lines that nearly every pull request changed.
  `scripts/ci/test_structure_docs.py` checks that the overview is complete. (#499)
