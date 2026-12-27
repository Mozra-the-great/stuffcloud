### Added

- An admin can ask admins or everybody for a second factor (`/admin/second-factor`, `/api/v1/settings/second-factor`,
  `stuffcloud-app settings put second-factor`; off by default). An account that its password alone logs in to then sets up an
  authenticator app or a passkey, logs out or deletes itself, and does nothing else before; its API tokens wait (#514).
- Every write and dry run of that setting says how many accounts have to set one up, and nobody turns it on for the own account
  without having one (#514).
- `GET /api/v1/auth/session` says `second_factor_setup_required`, `GET /api/v1/account/second-factor` and
  `stuffcloud-app 2fa-status` say whether the instance asks for one (#514).

### Changed

- `docs/api/permissions.md` has a column that says which routes stay open to an account without the factor it needs (#514).
