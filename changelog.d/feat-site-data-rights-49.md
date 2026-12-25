### Added
- The copy of an account can have the files of its sites (#49): `POST /api/v1/account/export?files=true` answers with a ZIP archive with every
  published and not yet published file and with the document as `account.json`. It is sent while it is read. When files are missing, the document and the
  comment of the archive say so and why: one site that cannot be read does not stop the others. A copy that breaks off ends as a broken transfer, and
  it ends with the session that asked for it, but not when a step-up gives that session a new token ([ADR 0058](docs/adr/0058-the-copy-of-an-account-has-the-files-of-its-sites.md)).
- The document of the copy says in `site_files` whether files of sites are missing, and at each site where they are or why they are left out (#49).

### Changed
- The page "Your data" downloads that archive instead of the document, and says when files of sites are missing in it (#49).
- The files of the sites of a deleted account go right after it, not up to a minute later (#49).

### Fixed
- The names of the sites of a deleted account, also held ones and those that an admin releases, leave the database file and its log after they are not needed any more. Before,
  they could stay readable there until another account was deleted (#49).
