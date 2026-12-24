### Added
- The serving layer for hosted sites (H-03, #47), as far as it goes before sites can be created. Caddy answers on two listeners: the LAN one
  serves every site, the tunnel one only public sites, and there an internal site, the app address and an unknown name get the same answer. An empty
  file per site says that it is served, to whom and how, and counts from the next request on. Headers and content types come from
  the tables of the threat model; service workers are refused, public sites show a warning page first, and the routes of `edge` are
  in place. The local development stack has three made-up sites to try it.
