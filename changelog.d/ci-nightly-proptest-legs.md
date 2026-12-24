### Changed
- The nightly property tests take every `*properties` file of `crates/core`, not only two of them (#372).

### Fixed
- The property tests that open a database for every case run the number of cases they were meant to (48 to 256 on a
  pull request, 528 to 2 816 at night). `PROPTEST_CASES` lifted that limit, so they ran 4096 and 500 000 and the
  nightly job was cancelled at its time limit (#372, #381).
- Two tests that stood in the way of the nightly run: one looped forever when a notice was never finished, one rejected so many of
  its cases that a long run gave up (#372).
