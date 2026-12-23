### Added
- The second factor can be managed in the web app at `/account/second-factor`: set up an authenticator app (QR code and secret
  as text), save the recovery codes (shown once, with copy and download), make new ones and turn it off. The page says
  before each step which sessions end and that API tokens stay, asks for the password (and a code) when the session is
  older than five minutes, and has a way on when an answer is lost or another tab was faster. The secret and the
  codes are never in an address, a storage, a cache or a request of the page. The account page shows the state. (#347)
- `GET /api/v1/features` names the shortest new password (`password_min_length`), and the pages that set a password
  show it. (#347)
