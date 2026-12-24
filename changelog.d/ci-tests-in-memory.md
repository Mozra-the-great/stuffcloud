### Changed
- CI: the Rust tests, the coverage run and the nightly property tests of the store keep their temporary databases in
  memory. On a runner with a slow disk the tests of `db` alone took more than 17 of the 20 minutes of the job. (#381)
