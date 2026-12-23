### Added
- Admin area: invitations (list, create, withdraw) and a reset link for an account by its login name. The link is shown once and can
  be copied; it is in no address, storage or message of the page. (#39)
- Admin area: service accounts with their role and API tokens (create, new secret, revoke), and the tokens of all accounts, which
  can be revoked there. Before a token is revoked or gets a new secret, the page shows which other tokens go with it. When an
  answer is lost, the page looks up what became of it and says when a link or secret was made that nobody has. (#39)

### Fixed
- Admin area: when the stored password of the mail server has to be entered again, the message also names the encryption, which
  the password is bound to since #366. (#39)
