### Added
- An admin can release a former address of the app before its 90 days are over, with the route, command and page of the other held names. It
  takes a confirmation of its own (`former_app=true`, `--former-app`), because whoever gets the name inherits the bookmarks and saved
  passwords of the old app. The address the app has now is never released. (#46)
### Changed
- A service account is not deleted while it has sites. The API, its dry run and `stuffcloud-app service-account delete` answer with the
  list of them (`stranded-sites`, reason `account_deleted`), and the page of the service accounts shows it with what to do. The
  sites of a person still go with the account. (#46)
