### Fixed
- An admin could take over the account of another admin by lowering its role, issuing a reset link and raising the
  role again (#388, ADR 0037). An account that was an admin now gets reset links only from the host, as an
  admin does; `meta.admin_until` of the account shows it.
- The invitations of an admin are revoked when the role is lowered, also those made with an API token and those of
  service accounts (#388).

### Added
- `stuffcloud-app user allow-reset-links <login>`: the operator lets reset links of an admin and by mail work again
  for an account that was an admin (#388).

### Changed
- When a person's role changes, the API tokens of the account with a scope beyond the role are revoked, with
  everything they made. They used to sleep and came back with the next promotion (#388).
