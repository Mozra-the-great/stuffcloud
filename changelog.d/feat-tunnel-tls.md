### Changed
- The way from the tunnel connector to Caddy is encrypted and checked (H-03, #47, ADR 0051): the tunnel listener speaks TLS only, with a
  certificate of Caddy's own authority that renews itself, and the connector trusts that authority through one mounted file. The
  dev stack has a container in the place of the connector. It needs Docker Engine 26 or newer now.
