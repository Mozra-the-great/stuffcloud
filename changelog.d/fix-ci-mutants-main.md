### Fixed
- CI: the full mutation runs finish within their limits again: `cargo mutants` builds incrementally with a profile of its own (one
  shard 24 minutes instead of 51), and mutmut no longer waits over a minute for every endless loop or fills the memory of the runner.
  The mutants, the limits and the gates are the same. (#368, #161)
