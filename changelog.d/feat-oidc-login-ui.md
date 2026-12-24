### Added

- Web pages of the login through an OpenID provider (part of #36): the button on the login page with the name from the settings, the page
  `/login/oidc` that finishes the login, and the choice of a login name for somebody new. German and English.

### Fixed

- `POST /api/v1/auth/oidc/account` says `taken` for a login name that somebody has, like the registration, and not `invalid_value` (#36).
