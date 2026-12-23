### Fixed
- Revoking or rotating an expired API token answers 404 and changes nothing any more. It also deleted
  the tokens that one had made, among them any that still worked because their expiry had been lifted,
  and did not say so. (#357)
- After the server's clock was set back, a session no longer lives longer by the time the clock had run
  ahead: the time of its last use is corrected at the next request. The same holds for the last use of an
  API token. (#357)
