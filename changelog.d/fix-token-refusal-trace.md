### Fixed
- Refused attempts to create, change or rotate API tokens leave a trace: a token that reaches for one it did
  not make, asks for more than it may do itself or was narrowed meanwhile, and an admin request for a
  person's token are counted in `stuffcloud_auth_rejections_total` (`foreign_token`, `beyond_issuer`,
  `issuer_narrowed`, `person_token`) and written to the audit log, at most once a minute per account and
  rule. (#367)
- When the audit row of a refused request or of a failed login cannot be written, the next one is tried
  after 5 seconds and not after a minute. While the database cannot be written the tries become rarer,
  down to one a minute of each kind for all accounts together. (#367)
