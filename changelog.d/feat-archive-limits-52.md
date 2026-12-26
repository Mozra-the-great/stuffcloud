### Added
- Limits of archives as settings (#52, ADR 0065): the settings group `archives` says how many times its own size may come out of an
  archive (`ratio`, 20 to 1000), and how many are unpacked at once in all (`at_once`, up to 16) and for one account
  (`at_once_per_account`, up to 4). The defaults stay 100, 8 and 1. API, command line, bootstrap file and the page `/admin/archives`.
- `GET /api/v1/hosting` says what an archive may take (`archives`) (#52).

### Changed
- An archive that is refused because too much comes out of it has the `reason` `ratio` instead of `too-much` (#52), and the page to
  upload says how much this server allows.
- All archives that are being unpacked share 520 MB of memory for the names of their files, and those of one
  account have 400 MB of it at most (#52). One that finds none left is refused
  with 429 and can be sent again.
