### Added

- Page for one's own API tokens (`/account/tokens`, #418), linked from the account page: which ones there are, what each may do in words,
  when it was made and last used; make one, give it a new secret, change its rights or its end, revoke one or all. Before a token goes,
  the page names the ones that go with it. The secret is shown once.
- Admin area (#39): a higher role of a service account names the tokens that work again.

### Changed

- Admin area (#39): the filters of the audit log and of the accounts are closed at first and named when they are set, so the list comes
  first, on a phone too. The rights of API tokens are in words, and the lists say when a token was made.
- The mail about a changed way to sign in and the hint on the account page lead to the page of the API tokens, to revoke those one does not know (#418).
