### Changed
- `stuffcloud-app token` and `service-account` write nothing before the first start has succeeded. A write
  after a first start that had failed on its bootstrap file left the instance without its first admin,
  its token and its settings. (#348)

### Fixed
- While another process holds the lock of the database, requests with a session no longer wait up to
  five seconds, and with them everybody else, for the write of its last use. An expired session and a
  login from the future are refused also when that cannot be written down. (#348)
- The answer to the creation of an API token, and its dry run, lists the live tokens that are deleted
  together with the account's expired ones (`cascaded`) (#348).
- Debug output shows no hash of a session, a CSRF token or an API token anywhere; the entry for #337
  said so too early (#348).
- The log line about the revoked example secret and the README name a command that works for a token with
  an admin scope: it needs `--expires` (#348).
