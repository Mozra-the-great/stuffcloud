### Changed
- CI: the Rust tests run in four legs, per profile the crate `db` and all others, because one leg reached its limit of
  20 minutes. A test holds that the legs run the tests of every crate in both profiles. (#381)
