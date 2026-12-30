### Added
- An admin can restrict an account to the login through the sign-in provider: in the list of accounts, with `PUT /api/v1/admin/users/{login}/sign-in`, or with
  `stuffcloud-app user sign-in <login> provider-only` on the host. Its password, passkeys, authenticator app, recovery codes and reset link are removed for good, none can be
  set up again, and its sessions end; the dry run says what goes. Sessions and API tokens of such an account work for a number of days after its last login there, 7 by default
  (settings group `provider-only`, `access_days`), so whoever is locked at the provider is out here too. The last admin with a password cannot be restricted. Lifting it gives nothing back, and says how many API tokens go on (#526).
- Accounts that a first login through the provider makes can begin restricted: `new_accounts` of the same group, off by default (#526).

### Fixed
- The mail to an owner whose sites go offline is sent again when a clock that was ahead had put its next attempt far into the future (#526, #570).
