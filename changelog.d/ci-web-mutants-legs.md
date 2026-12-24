### Changed
- CI: the mutation run of the changed TypeScript files of `apps/web` is split over four legs by file size, because
  a pull request that changed many of them passed the limit of 60 minutes. (#381)

### Fixed
- CI: the mutation run of a pull request no longer takes over results from the last run on `main`. Such a result
  could hide a surviving mutant when only a test helper or a component had changed. (#381)
