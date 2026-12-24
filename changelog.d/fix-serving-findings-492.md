### Changed
- The database writes every commit to the disk before it answers (`synchronous = FULL`, #492). A power failure could undo the last ones, so a
  site that was switched off could have been public again. A write costs one `fsync` more (ADR 0001 has the numbers).
- CI keeps the files of the Rust tests in memory, because each of their commits would wait for the disk now (#492).

### Fixed
- `edge` gets exactly the paths of its routes from Caddy, not what a client wrote for them, such as `/authorize%2f..%2f.stuffcloud/report` (#492).
- The tunnel listener speaks TLS 1.3 only for every name, not only for the one of the connector. A Caddyfile imports
  `stuffcloud_tunnel_tls_other` in the block `https://:<port>` for that (#492).
- While another process holds the lock of the routes, `app` and the host commands only take sites away and open none. They answer
  `still-served` and `/readyz` says "not ready" until it is certain what is served (#492).
- A host command that changes zones or sites warns when `STUFFCLOUD_ROUTES_DIR` is not set for it, because the web server
  is not told then (#492).
