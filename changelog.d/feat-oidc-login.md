### Added

- Login through an OpenID provider, API and host commands (part of #36, ADR 0043; set-up in `docs/OIDC.md`, tested provider authentik):
  the settings group `oidc`; login, choice of a login name, step-up, linking and unlinking (`/api/v1/auth/oidc...`,
  `/api/v1/account/identities`); `stuffcloud-app identity list|unlink`; `oidc` in `GET /api/v1/features`. The groups of the provider
  can set the role. The login with a password always stays. The web pages follow.
  Deleting an account also ends its open logins and choices of a name; the copy of an account names the provider where it
  set the role.
