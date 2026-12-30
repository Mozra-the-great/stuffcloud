### Changed
- The check for passwords that are easy to guess reads its lists once and follows only the words that go on with the next
  character. It takes a fraction of the time, with the same verdicts. (#563)

### Fixed
- The nightly deep tests stay within their time limits again (#563, #567): the tests of the database copy a migrated file instead of
  running every migration, a mutant of `web/` meets the tests of its own file first (this also shortens `web-mutants` of pull
  requests), the unit tests under Miri are three legs, and the Rust mutants have 48 shards instead of 36.
- The tests pass Clippy of the beta toolchain. (#567)

### Added
- The nightly run warns about each job that needed more than 80 % of its time limit. (#563)
