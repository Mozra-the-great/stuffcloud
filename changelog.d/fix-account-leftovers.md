### Changed
- When the rolling cap and the pause of the authenticator app hold at the same time, the answer and
  `Retry-After` are those of the one that ends later (#291). The API document names the cap of ten
  wrong codes in 24 hours at both operations that check a code.
- "Log out everywhere" and a password reset end the wait for step-ups and password changes that
  attempts from a stolen session caused (#331).
- The development stack gives Caddy a fixed address and trusts only that one as a proxy, not its
  whole network (#334).
- The property tests that open a database follow `PROPTEST_CASES`, and the nightly run includes them
  (#291).

### Fixed
- An API token that loses a permission (its scopes are narrowed, or its account gets a lower role)
  while a request of it runs writes nothing with that request and gets 403. A service account could
  undo its own demotion with a request it had held open. (#334)
- A login no longer ends a session whose token was rotated after the login was sent (#334).
- After the server's clock was set back, a login or step-up from the future never counts as a recent
  proof again, and no wait is longer than its rule says (#331).
- README: what a proxy in front of Caddy needs, because the app cannot recognise it when it is
  missing from the list (#334).
