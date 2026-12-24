### Added
- Single sign-on: a dry run of the settings says how many accounts lose the login through the provider by a new issuer or a reset, and how
  many of them have neither a password nor a passkey (`lost_logins` in the API and on the command line, in words on the settings page). (#479)
- The settings page of the single sign-on says when groups give roles and none gives the one of an admin. (#479)

### Changed
- Linking an account with the sign-in provider asks for a new login there, also when somebody is logged in at the provider, and says once
  which account was linked. A provider that does not say when somebody logged in (`auth_time`) gets a clear answer
  (`409 provider-without-login-time`), for a link and for a confirmation. (#479, ADR 0054)
- The way back from the provider is sent on by itself only when the sign-in began in that tab; otherwise the page asks first. (#479)

### Fixed
- The advice after a password reset and after a change that somebody does not know also names accounts of the sign-in provider that somebody
  else may have linked. (#479)
- The settings pages say to whom a secret from a variable is sent, as they did for one that is typed in, and that accounts made by the provider
  need a password link when the issuer changes. (#479)
