### Added
- Sites can be hosted through the API (H-05, #49): make a site with a chosen or drawn name, start a version, send, list and remove files,
  publish it for a time or for good, set a new end, change who can see it, take it offline, put it up again and delete it
  (`/api/v1/sites`, `/api/v1/hosting`). It needs an account or an API token; anonymous hosting is #54.
  The operator turns it on with `STUFFCLOUD_SITES_DIR`; without it nothing else changes. It cannot be, contain or be in the data directory ([ADR 0057](docs/adr/0057-hosting-in-the-running-app.md)).
- The app ends sites when their time is over, deletes them after the grace, finishes publishes that were cut off, deletes the files of
  deleted sites, and drops new versions that nobody touched for 7 days (#49).
- Admins list, take offline and delete the sites of everybody: `/api/v1/admin/sites` and `stuffcloud-app site list|get|take-down|delete` (#49).
- Limits of hosted sites in the settings group `quotas`, on the admin page too: size, files and directories of a site, and the storage of an account
  (200 MB, 5 000, 5 000 and 5 GB). Uploads, other requests for files and new sites have a pace (#49, #50).
- Metrics `stuffcloud_site_storage_closed`, `stuffcloud_site_storage_unsettled`, `stuffcloud_site_removals_waiting` and
  `stuffcloud_site_removals_oldest_seconds` (#49).
- The local development stack hosts sites below `hosted.localhost` (#49).

### Changed
- `PUT /api/v1/settings/quotas` and `stuffcloud-app settings put quotas` need all five fields now, not only `sites_per_account` (#49).
