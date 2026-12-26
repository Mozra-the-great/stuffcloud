### Fixed

- Tests: a test of the ZIP reader no longer runs for ever when the reader makes a mistake, so the nightly mutation run ends such mistakes in
  seconds and not after 15 minutes each (#549). The app itself was not affected.
