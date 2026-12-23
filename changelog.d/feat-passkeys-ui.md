### Added
- Passkeys in the web app (#34, ADR 0031): sign in with a passkey, use one as the second step after the
  password, or confirm a session with one in place of the password. `/account/passkeys` lists, adds, renames
  and removes them, shows the recovery codes of the first one once and says which sessions end. Without
  passkeys in the browser, or without a secure connection, a text says so and the password keeps working.

### Changed
- The page of the second factor and the account page count a passkey as a second factor: they no longer say
  that it is off when only the authenticator app is, and recovery codes can be renewed there. (#34)
