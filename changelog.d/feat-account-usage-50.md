### Added
- The account area has a page for the storage of the own sites, `/account/usage`: what they use of the limits, and the size and the files of each site (#50).
- An admin sees what every account uses, the most storage first, and changes its limits there (#50): the page `/admin/usage`, `GET /api/v1/admin/usage` in pages, and
  `stuffcloud-app usage list`.
- An admin sees how much room the disk with the sites has, how much of it uploads leave free, and whether they are refused at the moment (#50): on the same page,
  `GET /api/v1/admin/usage/disk`, and `stuffcloud-app usage disk`.
