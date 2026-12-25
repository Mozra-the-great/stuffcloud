### Added
- The database and `STUFFCLOUD_SITES_DIR` have the same id (#503). An existing installation gets it by itself at the first start. Another directory is refused, also an
  empty one, and one with files that the database does not know, until the operator makes the file `.work/hand-over` in it (SPEC 11).
- An admin and `stuffcloud-app site delete` can delete a site whose row cannot be read, with its files (#503).

### Changed
- The copy of an account has `unreadable_sites`: the numbers of sites that are missing because the server cannot read what it has stored about them (#503).

### Fixed
- Hosting (#503): a disk that is not mounted no longer costs deletions that wait, new versions or first publishes. One site that cannot be read
  no longer keeps its owner from deleting the account or from getting the copy, and one zone that cannot be read no longer makes `GET /api/v1/hosting` fail for
  everybody; both are logged with their ids. A publish that is blocked by something foreign is named in the log also when it was the only site.
- Hosting starts on a disk without any room, and deletes before it makes anything (#503).
