### Changed
- A write that is refused because its API token lost a permission while the request ran is counted in
  `stuffcloud_auth_rejections_total` (`permissions_reduced`) and written to the audit log, at most once
  a minute per account (#342).
- The smoke test of the development stack sends forged `X-Forwarded-For` values from another container,
  and a unit test pins the one trusted proxy address (#342).
- In the database crate, helpers that write take a transaction, so the compiler refuses a write that
  skips the check of the caller (#342).

### Fixed
- Step-ups and password changes held open across "log out everywhere", a logout, a rotation or a
  password reset check no password any more. They gave the holder of a stolen session eleven more
  guesses and could hold back the owner's next step-up. (#342)
- After the server's clock was set back, a new login is no longer ended at once by the limit of sessions
  per account (#342).
- After the server's clock was set back, the cap of ten wrong codes in 24 hours ends after a day at the
  latest. The entry for #331 says that no wait is longer than its rule; this one still was. (#342)
- "Log out everywhere" and a password reset end the wait for step-ups also when the client hangs up
  before the answer (#342).
