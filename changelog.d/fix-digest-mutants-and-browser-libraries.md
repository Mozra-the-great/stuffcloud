### Changed
- The hash tool: the constants of SHA-2 are written out instead of computed when the tool loads, and only the worker
  loads the code that hashes files, so the page loads less. A broken constant fails at once in the mutation run,
  where it was an endless loop before. (#381)

### Fixed
- CI: the end-to-end jobs no longer install system packages with `apt`, which once took 17 of their 20 minutes. The
  runner image has the libraries; a step starts the browser first and says so when one is missing. (#381)
