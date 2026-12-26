### Added
- The app has a limited number of connections and requests at once, with places of their own for the health check, for people who are logged in and for strangers. When they are
  taken, the client goes that has kept the server waiting for the longest. New in the metrics: `stuffcloud_connections_open` and
  `stuffcloud_clients_turned_away_total`. `docs/CONNECTIONS.md` says what the reverse proxy does and what the app does. (#541)

### Changed
- The head of a request has 10 seconds and 64 KiB, and a JSON body has to arrive with a lowest speed. An account can have 64 requests at once, where a new one takes the place
  of one whose body does not come, and a client has to take its answers. (#541)
- A stop waits 8 seconds for clients and requests at most. Before, a client with half a request could hold it up without an end. (#541)

### Fixed
- `GET /api/v1/openapi.json` made the whole document again for each client: 300 of them that did not take the answer cost 800 MB, without a login. (#541)
