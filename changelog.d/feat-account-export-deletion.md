### Added

- A copy of everything that is stored about an account, as one JSON document: `POST /api/v1/account/export` for its owner, after
  confirming the session, and `stuffcloud-app user export <login>` for the operator (#41).
- Deleting an account for good, with everything stored about it: `DELETE /api/v1/account` for its owner, `DELETE
  /api/v1/admin/users/{login}` for an admin and `stuffcloud-app user delete <login>` for the operator, each with a dry run. The last
  usable admin stays, a last mail says that it is done, and the database file is cleaned within about ten minutes (#41).
- `docs/ACCOUNT-DATA.md`: what is stored about an account, table by table, for how long, and what a deletion does not reach (#41).

### Changed

- The `ETag` of an account contains its number: one read before a deletion does not fit a new account with the same login name (#41).
- A mail that waits for its next attempt is dropped when its account was deleted (#41).
