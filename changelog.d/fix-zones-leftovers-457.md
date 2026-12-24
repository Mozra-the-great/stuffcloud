### Added
- An admin sees which names of deleted sites are still held in a zone and can release one before its 90 days are over:
  `GET /api/v1/zones/{domain}/held-names`, `DELETE /api/v1/zones/{domain}/held-names/{name}`,
  `stuffcloud-app zone held-names|release-name`, and on the page of the zones. Each release is in the audit log. (#457)
- The settings group `quotas` with `sites_per_account` (default 100): how many names an account may take up, its sites and the names held
  for it together. (#457)
- The problem type `unreadable-document`: a stored settings group without its shape says how to replace it, and
  `stuffcloud-app settings get` prints the stored text. (#457)
### Changed
- After a move of the app its former address stays reserved for 90 days, so that no site inherits its bookmarks, saved passwords
  and browser storage. (#457)
- The answer to a write of a zone, also a dry run, says when the zone takes the name of a site that was deleted a short time ago. The page
  shows it before the change is saved. (#457)
- The question before a zone is enabled says that its public sites can be reached from the internet again. (#457)
### Fixed
- The instance-wide reserved names take built-in names too, and a stored list that cannot be read stops new sites with an error
  instead of freeing all of its names. (#457)
- The page of the zones no longer writes the name of the DNS provider in small letters, so a credential that was pasted there by mistake is
  refused and not stored. (#457)
