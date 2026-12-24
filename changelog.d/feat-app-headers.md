### Added
- The app is served with its full header set: a strict Content-Security-Policy, no foreign frames, no unneeded browser features, HTTPS only.
  Caddy's configuration for it is generated from one table (`stuffcloud-app caddyfile`), and the end-to-end suite runs under the
  same headers in Chromium and Firefox. (#47)

### Fixed
- Caddy no longer tells browsers to keep the answer to a missing asset for a year. (#47)
