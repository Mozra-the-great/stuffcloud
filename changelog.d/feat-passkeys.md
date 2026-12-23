### Added
- Passkeys, API and command line (A-04, #34, ADR 0031): log in with a passkey alone, without a login name,
  a password or a code; use one as the second step after the password, or to confirm a session (step-up).
  Up to 20 per account, listed, renamed and removed below `/api/v1/account/passkeys`; adding and removing
  need a fresh step-up. The last way to log in cannot be removed. `GET /api/v1/features` says whether the
  app address can have passkeys (a domain name with `https`, or `localhost`). On the host:
  `stuffcloud-app passkey list|get|rename|delete`. The web pages follow.

### Changed
- An account with a passkey no longer logs in with the password alone; its first second factor, an
  authenticator app or a passkey, brings the recovery codes, and they stay until the last one is removed.
  (#34)
- `stuffcloud-app 2fa-reset` removes the passkeys of the account as well, and `2fa-status` counts them. (#34)
- A new host in `STUFFCLOUD_APP_URL` makes the passkeys of the old one unusable; they are listed as such
  and the second step stays on. (#34)
