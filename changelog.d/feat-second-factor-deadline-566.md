### Added

- Whoever lacks the second factor that the server asks for has 30 days to set one up; admins change that at `/admin/second-factor`
  (`deadline_days`, 1 to 365). After that the account is locked until an admin releases it, which gives the whole time again
  (`POST /api/v1/admin/users/{login}/second-factor/release`, `stuffcloud-app user release <login>`, the list of accounts). An
  admin is locked for it only while another one who can log in is in time or has a factor, and nobody is locked by the update (#566).
- The page of the second factor says until when there is time, a mail reminds once before the end, and the list of accounts says who
  lacks a factor, until when, and who is locked (#566).

### Changed

- `PUT /api/v1/settings/second-factor` needs `deadline_days`, and its answer says how many accounts are locked at once
  (`factor_demand.locked`) (#566).
- An account whose time for a second factor is over can no longer set one up or delete itself with its password alone: a login answers
  `403 second-factor-overdue`, and a session from before can only log out. Sites and edit links go on (#566).
