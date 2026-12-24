### Fixed
- End-to-end tests: the accessibility check no longer opens a second page for every scan, in which Firefox sometimes
  hung until the test timed out. It checks the same rules, frames included, and is about twice as fast. (#381)
- A unit test of the QR code tool no longer fails on a busy machine. (#381)

### Changed
- CI: the `lighthouse` job no longer installs system packages with `apt`, like the end-to-end jobs. (#381)
- A frame that the accessibility check cannot scan now fails it instead of being left out. (#381)

### Removed
- The dev dependency `@axe-core/playwright`; the check uses `axe-core` directly. (#381)
