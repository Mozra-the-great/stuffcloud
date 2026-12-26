### Changed
- **Needs a step by hand on an instance that runs `edge`**: `edge` reads its file through a group of its own (65531) and no longer through
  that of `app`, so nothing else of `app` could be read with it (#104). Give the directory to that group and `app` the group as an additional
  one, and update `app`, `edge` and Caddy together (docs/EDGE.md, "Updating"). With only some of the steps sites with a password are closed, and
  the logs name the group that is missing. With new images and none of the steps everything runs on with the group of `app`, and only a
  warning of `app` says so.
- After wrong passwords for a site the wait grows up to 10 minutes instead of 60 seconds (#104). Everybody behind one IPv4 address shares it.
  For the addresses of one IPv6 /56 together it stays at 60 seconds. The page says how long the wait is.

### Added
- `edge` says in its log at the start when it cannot read its file, and why: no file, or which group it needs (#104).
- The hardening gate refuses a service with the group of another user, a user without a group, additional groups that nobody reviewed,
  and an `edge` that shares its user or group with another service (#104).

### Fixed
- Whoever had waited after wrong passwords and then met a busy `edge` had to wait for all of it again (#104).
- `stuffcloud_site_routes_missing` counts the sites with a password when `edge` cannot read its file because `app` lacks the group (#104).
- `app` warns when others may write into the directory of the file for `edge`, and does not follow a link in its place (#104).
- The lock file of the routes in the data directory was readable for every user of the host, so any of them could hold the lock and keep the
  app from taking sites offline. It is owner-only now, also on an instance that has one (#104).
