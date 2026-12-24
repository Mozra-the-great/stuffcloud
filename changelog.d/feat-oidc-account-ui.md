### Added

- Page `/account/provider` (part of #36): link the own account with one at the OpenID provider and unlink it, with the reason when it is the
  only way to sign in. A session can be confirmed through the provider, next to password, code and passkey. German and English.
  When somebody else has signed in in another tab by the time the browser comes back, nothing is linked or confirmed for them.

### Fixed

- The page "Your data" no longer says that the account is probably deleted when the server had just said that it is still there and
  somebody else signed in after that. (#453)
