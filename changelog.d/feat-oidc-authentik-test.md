### Added

- The login through an OpenID provider is tested against a real authentik in containers, on every pull request and on your own machine
  (`compose.authentik.yml`, `docs/OIDC.md`, #36).

### Fixed

- A step-up through authentik works more than once in the same session there: authentik asked for the password only the first time, and every
  later step-up was refused (#36).
