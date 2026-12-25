### Changed
- While hosting is switched off (`STUFFCLOUD_SITES_DIR` is not set), an account that still has files of sites cannot be deleted, neither by its owner nor by an admin
  or on the host, and the dry run says so too (`site-files-remain`, #527). Nobody would delete the files. They count also when the sites are deleted already. All other accounts are
  deleted as before. A service account stays the same way. The pages say why and what helps, and `docs/ACCOUNT-DATA.md` has the steps for the operator, also for lost
  files ([ADR 0045](docs/adr/0045-export-and-deletion-of-an-account.md)). Files that earlier deletions left behind are still removed when hosting is on again.
