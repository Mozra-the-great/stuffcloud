### Added
- The owner of an account gets a mail, in German and English, when a passkey is added or removed, the authenticator
  app is turned on or off, the recovery codes are renewed, or the password is changed or reset. (#361)
- The account page lists the last changes to how you sign in, also without mail; so do
  `GET /api/v1/account/sign-in-changes` and `stuffcloud-app sign-in-changes <login>`. (#361)
