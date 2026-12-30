### Added
- Sites without an account (H-10, #54, ADR 0083), in zones whose setting `anonymous_hosting` is on (off by default), for clients in the local network, through the API for now.
  `POST /api/v1/anonymous-sites` makes a site and shows its key once; with `Authorization: SiteKey <key>` the routes below `/api/v1/anonymous-site` fill, publish, take down and delete it.
  Such a site is always internal, has a drawn name, runs no scripts, has no program files and ends 30 days after it was first published at the latest.
  When the zone switches it off, these sites are offline at once.
- The settings group `anonymous-sites` (#54), with a page in the admin area: 10 MB, 100 files and 100 folders for each site without an account, 30 days, and 100 sites with 1,000 MB for all of them together.
  Clients without an account also have paces for each line and network, in memory and without storing addresses, and a part of the places for uploads.

### Changed
- The audit log names who works on a site without an account as `anonymous` or `site:<id>/key` (#54).
