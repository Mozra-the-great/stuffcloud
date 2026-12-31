### Added
- Moderators can do more about a reported site (#55, ADR 0084): delete it, write a message that its owner reads, disable the account of
  the owner (ordinary users only, after a new proof of who asks), and block a site that nobody reported, by its address. `stuffcloud-app
  report ban-owner` and `site-block get|put` do the same on the host.
- A blocklist of files, paths and texts (#55, ADR 0084). Every version is compared with it before it goes online: files, folders, archives, texts,
  edit links and sites without an account. The files of a site that is taken down go on it by themselves. `/api/v1/admin/blocklist`,
  `stuffcloud-app blocklist`, and "Blocked content" in the admin area. The settings group `blocklist` says how many entries there can be.
- The owner of a blocked site sees that it is blocked and can send one appeal for each block: on the page of the own storage, with
  `POST /api/v1/sites/{domain}/{name}/appeal`, or `stuffcloud-app site appeal` (#55, ADR 0084).
- What an operator of a public server does about reports: `docs/EDGE.md`, "Dealing with them" (#55).

### Changed
- A name that is held only because reports wait is given back when a moderator closes them without a measure, and counts for the number
  of sites of the account until then (#55).
- Every deletion of a site says the same about its name, whether reports wait or not (#55).
- The entity tag of a blocked site for moderators is the one of the block, `block_etag`, and no longer the one of the site (#55).

### Fixed
- When there is no place for more reports, the ones that found none no longer hold up the reports about other sites behind them (#55).
