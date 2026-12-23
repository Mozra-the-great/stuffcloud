### Added
- Account administration, API and command line (A-09, #39): admins list, search and filter the accounts
  of persons, change a role and disable or enable an account (`GET /api/v1/admin/users`, `GET` and `PUT
  /api/v1/admin/users/{login}`, on the host `stuffcloud-app user list|get|put`). Disabling ends the
  account's sessions, API tokens, sign-in challenges, reset link, the reset links it
  issued and its invitations at once; enabling gives
  none of them back. The last admin who can log in stays, nobody changes their own account, and a change
  needs a session that just confirmed its password, never an API token (ADR 0033). A disabled account cannot
  log in with a passkey either; its passkeys work again once it is enabled. A refused attempt to take the last
  admin or to change the own account is counted and written to the audit log.

### Changed
- An API token that has `admin:users:read` already can now list the persons' accounts: login name, e-mail
  address, role, state, and whether there is a password and a second factor. (#39)
- The reset links that an admin issued for others end when the admin loses the role. (#39)
- The audit log keeps the value before and after a change of an account's role or state. (#39)
