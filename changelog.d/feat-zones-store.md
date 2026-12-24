### Added
- Rules and storage for zones and the names of sites: which domains and sub-levels a zone can have, who may host there with which
  visibility, reserved names in four layers, and a hold of 90 days on the chosen name of a deleted site. The API and the host
  commands follow in their own pull request. (#46)
- The problem type `stranded-sites`: a change that sites are in the way of is refused with the list of them, first for the settings
  group `reserved-names`. (#46)
- The copy of an account has its sites, the names held for it and the zones that name it; deleting an account deletes its sites. (#46)
### Changed
- The app does not start on an address that a site has. (#46)
