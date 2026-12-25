### Added

- `docs/security/auth.md`: the threat model of the login and the accounts, a check against OWASP ASVS 5.0.0 level 2, and what is open
  or accepted (#43).
- The guide for single sign-on says what still works here when somebody is removed or locked at the provider, and what to do then:
  disable the account here (#43).
- The audit log has a row when a right password waits for the second step (`login.second_step_started`) and one for a wrong code while
  an authenticator app is set up (`totp.confirmation_failed`), each at most once a minute per account (#43).

### Changed

- When too many logins with a passkey or through the provider are open at once, the client with the most of them loses its oldest, and no
  longer whoever began first (#43).
- `stuffcloud-app 2fa-reset` also says that API tokens and links to a sign-in provider stay (#43).

### Fixed

- A session that was started while the clock of the server ran ahead ends once the clock is right, with a tolerance of 60 seconds.
  Before, it lived longer by the whole error. The same holds for invitations, reset links, the second step of a login and the set-up of an
  authenticator app. A clock that starts far in the past therefore ends all sessions: everybody logs in once more (#43).
- A reset link that was made while the clock ran ahead no longer holds back new reset mails (#43).
