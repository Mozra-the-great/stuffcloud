### Fixed

- Login through a provider (#448, part of #36): a client secret that was changed at the provider, or a provider that is down, no longer counts
  as a wrong password, so it cannot lock the login with a password any more. It has a count of its own, and the log names the cause.
- A ticket for the choice of a login name no longer sets the role of an account the person has by now (#448).
- The number of a removed link to a provider is never given again, so rows of the audit log stay clear (#448, migration 23).
- An issuer with `http` is asked only at a loopback address, whatever its name resolves to (#448).

### Changed

- `docs/OIDC.md` says which id the provider has to send as `sub`, and how to stop trusting a stolen signing key at once (#448).
