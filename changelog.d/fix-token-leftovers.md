### Changed
- An account never has more than 100 API tokens in the database, expired ones included: creating a
  token deletes the account's expired ones first (#337).
- The periodic purge deletes expired API tokens in batches, so requests are not held up (#337).
- The check of the bootstrap token's secret also refuses any repeated text of up to 32 digits and the
  documented example with a few digits changed (#337).
- After the first start an empty, unreadable or invalid bootstrap token file gives a warning and no
  longer stops the app (#337).
- CONTRIBUTING and ADR 0007 state the present size and duration of the Python mutation run (#337).

### Fixed
- An instance that was set up with the example secret of the API documentation revokes that token,
  and everything it made, at its next start. The log says how to make a new one. (#337)
- While another process holds the database lock, a request with an API token no longer waits up to
  five seconds to record the token's last use (#337).
- An API token that was just made or rotated through the API works at once at an address that is over
  its limit of unknown tokens (#337).
- After the server's clock was set back, a busy API token waits for one request and not until the clock
  has caught up (#337).
- Debug output of the app no longer contains the hashes of the live API tokens (#337).
