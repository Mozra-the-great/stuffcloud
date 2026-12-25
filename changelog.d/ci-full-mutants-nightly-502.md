### Changed

- The full mutation run of the Rust code runs only at night, in 24 shards, and no longer after each merge; a pull request still
  tests the mutants of its own lines (#502).
