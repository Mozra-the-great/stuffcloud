### Added
- A site from one ZIP archive: `POST /api/v1/sites/{domain}/{name}/archive` makes a new version with everything in it, or none at all. The archive is
  unpacked while it arrives, by a strict reader of our own. Links, unsafe or colliding names, encrypted entries, zip bombs and archives that two programs could
  read differently are refused, and the problem document names the entry (`archive-refused`). `?dry_run=true` checks it and stores nothing. One folder
  around everything is taken away, and `__MACOSX/`, `.DS_Store` and the like are left out; the answer says both. (#52)
- `stuffcloud-app site check-archive <file>` says on the host what the API would say about an archive. (#52)
### Changed
- A version without `index.html` at its top cannot be published any more (`409`): a visitor of the site would find nothing. What is online already stays. (#52)
