### Added
- Sites whose owner may no longer host them stay online for 7 more days and then go offline, without anything being
  deleted; they come back with the right. The API says since when, until when and why (`meta.hosting_lost`), the owner
  gets a mail when a mailer is set up, and the audit log has the start, the end and the return. (#525)
- A change of a zone or of a role says in its answer and its dry run how many published sites of how many accounts go
  offline and when, and how many return; the admin pages show it before the change. (#525)
- The list of all sites can be filtered by it: `hosting=allowed|lost` in the API, `site list --hosting` on the host. (#525)

### Changed
- After the update, sites whose owner has lost the right already get 7 days, which begin when the app has run for an hour. Before, they stayed
  online until their own end. (#525)
