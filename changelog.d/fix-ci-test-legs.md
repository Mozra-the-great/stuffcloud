### Changed
- CI runs the Rust tests of the debug and the release profile side by side, in two legs of the job `test`. One
  after the other they had grown past the twenty minutes of the job; tests, cases and limit are the same. (#39)
