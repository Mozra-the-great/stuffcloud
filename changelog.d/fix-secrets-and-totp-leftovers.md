### Changed
- The audit row of a refused request with an API token names the token (`user:<id>/token:<token id>`), so that
  its owner knows which one to revoke. (#383)
- While the secrets key is not usable, codes of an authenticator app and new enrolments are answered from the
  sixth attempt of an account on without another try, for 1 to 60 seconds (`Retry-After`). Recovery codes,
  passkeys and other people behind the same address are not held back, and the log has one line a minute. (#373)
- The start and `stuffcloud-app secrets rewrap` warn when TOTP secrets in plain text turn up that the app did not
  write. (#373)

### Fixed
- A stored password that does not open: the admin area, the log at the start and `stuffcloud-app secrets rewrap`
  say first that somebody may have changed the mail server and that host, port and encryption have to be
  checked. The page names the server that gets a password next to the field. (#383)
- `PUT` of the right document repairs a row that was changed in the database; it used to answer `unchanged`. (#383)
- The log says when audit rows of refused requests or failed logins are missing. (#383)
- README: when the secrets key is lost for good, a new key comes first, then the recovery codes. (#373)
