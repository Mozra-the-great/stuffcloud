### Added
- `edge`, the only process that the internet will be able to reach (H-19, part 1 of #104, ADR 0060): it asks visitors for the password
  of a site, sets a signed `__Host-` cookie for 12 hours and slows guessing down, for each client, home line and site, without keeping
  an address. Forms have places of their own, so slow ones cannot keep protected sites from answering. It reads one small
  file, without anything about accounts, that `app` will write for it (`crates/edge-db`). Own image (`docker/edge`), tests behind a real
  Caddy, fuzz targets, a review checklist (`docs/security/edge-review.md`) and a CI gate on what it may depend on.
  **Not in use yet:** no site can get a password, `app` does not write the file, and the process is in no compose file. That is part 2.
