### Added
- When an admin is demoted or disabled, the answer (`PUT /api/v1/admin/users/{login}`, `stuffcloud-app user put`, a dry run
  too) names the service accounts with more than the role `user` in `service_accounts_to_check`: they stay, also when that
  admin made them. (#399)
### Fixed
- Ending a token no longer reads the whole audit log to find the invitations it made; demoting an admin with many
  tokens on an instance with a long log could block the app for seconds. (#399)
- ADR 0035 and 0037 say what a clock that was behind does to the audit log, what a demotion does not end, and which former
  admins have no mark. (#399)
