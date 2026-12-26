### Added

- The page `/account/sessions` lists where you are signed in: since when, last used, and with a password, a passkey or the sign-in provider. A single session can be
  ended there after a confirmation, and signing out everywhere is next to it without one. Neither the browser nor the address is stored (#512, ADR 0075).
- An admin can sign a person out everywhere without disabling the account, on request with the API tokens and edit links (`/admin/users`,
  `DELETE /api/v1/admin/users/{login}/sessions`) (#512).
- `GET /api/v1/account/sessions` and `DELETE /api/v1/account/sessions/{id}`, and on the host `stuffcloud-app session list|end|end-all <login>` (#512).
- The copy of an account says how each session began (#512).
