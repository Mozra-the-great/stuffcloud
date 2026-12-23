### Changed
- CI: a red night of the deep tests opens one issue, which later red nights update and the next green night closes. (#372)

### Fixed
- CI: the nightly deep tests can pass again: Miri runs `crates/core` in five parallel legs, with every test file in one of them, and
  the regression test that alone took over an hour there does the same checks with less work; the tests are clean under the lint
  `assert_is_empty` of the beta toolchain. (#372)
