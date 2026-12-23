### Added

- Admin area, "Audit log" (`/admin/audit`, #39): who changed what and when, newest first, found by account, action, object, area and
  time. A long search says that it is running and can be stopped and continued.
- Admin area, API tokens (#39): change the rights or the expiry of a token of a service account, and revoke all tokens of an account at
  once. Before that, the page says which tokens go.
- Admin area (#39): a new role names the API tokens it revokes, for people and for service accounts; a setting that is managed as code
  says so before it is changed; the list of invitations says who made each one; the lists of accounts show the number that the audit
  log uses.

### Changed

- The role of a service account changes only after a question (#39).
