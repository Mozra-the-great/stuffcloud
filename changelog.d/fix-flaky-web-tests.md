### Changed
- Slow web tests are cheaper or split, with the same checks and the same time limits, so that a busy machine does
  not push them over the limit. The logic of the API client's generation script runs in the test process (#381).
