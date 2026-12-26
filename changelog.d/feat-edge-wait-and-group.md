### Changed
- **Needs a step by hand on an instance that runs `edge`**: `edge` reads its file through a group of its own (65531) and no longer through
  that of `app`, so nothing else of `app` could be read with it (#104). Give the directory to that group and `app` the group as an additional
  one, and update `app`, `edge` and Caddy together (docs/EDGE.md, "Updating"). Until then sites with a password are closed, and the logs name
  the group that is missing.
- After wrong passwords for a site the wait grows up to 10 minutes instead of 60 seconds (#104). Everybody behind one IPv4 address shares it.
  For the addresses of one IPv6 /56 together it stays at 60 seconds.

### Added
- `edge` says in its log at the start when it cannot read its file, and why: no file, or which group it needs (#104).
- The hardening gate refuses a service with the group of another user, a user without a group, and additional groups that nobody reviewed
  (#104).

### Fixed
- The lock file of the routes in the data directory was readable for every user of the host, so any of them could hold the lock and keep the
  app from taking sites offline. It is owner-only now, also on an instance that has one (#104).
