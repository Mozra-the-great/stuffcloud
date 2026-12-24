### Changed
- CI: the tests of the crate `db` run in two halves per profile, because one leg reached its limit of 20 minutes. The
  second half skips exactly what the first one names, so a new test is always in one of them. (#381)
