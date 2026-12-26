### Changed
- Signing out and withdrawing an API token or an edit link have a few places for requests of their own, so they also work while a stolen session
  keeps all 64 places of the account busy (#547).

- Logging in, registering and resetting a password always take a place for clients that are not logged in, also when the browser still sends the
  cookie of a session (#547).

### Fixed
- When an account has all its places for requests, a session or token with many of them makes room itself. A flood of half requests out of a
  stolen session no longer ends what the owner sends from another one (#547).
- How slowly a client takes an answer counts for each answer and no longer for the whole connection: behind a proxy somebody could be cut off
  because of the one before (#547).
