### Added
- Registration, password reset, profile and password change in the web app (part 2 of #141,
  [ADR 0030](docs/adr/0030-link-secrets-and-password-pages.md)): `/register` (open sign-up or with the link
  of an invitation), `/password-reset` (asks for a link by mail where the instance sends mail, and sets the new password with the
  link) and `/account/password`. The secret of a link is taken out of the address before the page draws and goes into the body
  of one request only. What is offered comes from the API: the login page links to the registration
  when everybody may register. The answer to a reset request is the same for every name. The pages say what ends:
  a reset ends every session and every API token, a change ends the other sessions and leaves the API tokens. A
  password change confirms an older session by itself and asks for a code when the account has a second factor. (#141)
- The account page shows the e-mail address, the role and the day the account was created. (#141)
