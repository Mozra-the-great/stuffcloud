### Added
- `app` tells Caddy which sites there are (H-03, #47): with `STUFFCLOUD_ROUTES_DIR` set it keeps the files that switch sites on as the
  database says, at the start, after every change before it answers, and every minute. A site that cannot be taken down answers `503`
  `still-served` (also when the same request is sent again), makes `GET /readyz` fail and is tried again; the metrics `stuffcloud_site_routes_left_open`, `..._missing` and
  `..._unchecked` count what is wrong (ADR 0050).
- The sites of a disabled account are offline and come back as they were when it is enabled. The answer to the change, also of a dry run, and
  the question in the admin area say how many (`sites_offline`, `sites_online`; ADR 0050, #47).
- Somebody who deletes their account hears it when one of its sites could not be taken down yet (#47).
- The warning page before public sites can be switched off for a zone (`interstitial`), from the next request on (#47).

### Changed
- A site whose files are missing gets the answer of an unknown name instead of a page of its own (#47).
