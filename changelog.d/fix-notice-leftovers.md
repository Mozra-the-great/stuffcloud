### Added
- The owner is told, by mail and on the account page, when a session makes an API token or gives one a new secret, more
  scopes or a later end; also when the operator does it on the host. (#415)

### Changed
- Renaming a passkey needs a session that has just confirmed itself; an API token can no longer do it. The list shows the
  time next to the date. (#415)
- The mail about a changed way to sign in names everything to do when it was somebody else, and so does the account page. (#415)

### Fixed
- Mails that a relay keeps deferring no longer delay the notices and reset links of other accounts, and a notice survives
  a restart and mail settings that are broken for less than an hour. (#415)
- The last second factor that works is not removed while an unusable passkey keeps the second step on and no recovery code
  is left (`409 last-second-factor`). (#415)
