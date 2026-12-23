### Added
- Threat model and header policy of the hosting engine, `docs/security/hosting.md` (H-01, #45), approved by the
  owner: threats with the issue and test that answer each, reserved names, exact header sets per kind of page, a
  content-type table and the accepted risks. No hosting code yet.
- ADR 0032 (#45): sites of accounts load from anywhere but send only to themselves, and no hosted site can register
  a service worker.
