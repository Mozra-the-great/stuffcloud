### Added
- Settings of texts (#51, ADR 0068): the settings group `texts` says how many files a text can have, how large a file and all of them can
  be, below fixed bounds, and whether texts can show pictures. What is stored already stays, whatever the group says later.
- Pictures in texts (#51, ADR 0068): the field `pictures` of a text shows the pictures of its Markdown files instead of links to
  them. It is off at first, only `https:` addresses are loaded, and without a referrer. The server that a picture is on learns the
  network address of every reader. When the admin forbids pictures, no page loads one from the answer on. `PUT .../text` needs the new field.

### Changed
- The web server gives texts headers of their own that allow no scripts and nothing from elsewhere (#51). **Caddy and the app have to
  be updated together**: an older `serving.caddy` does not know the new route files and answers "not found" for texts.
- An account can read texts one after the other, for a share of the time (#51): one that takes its answers slowly no longer keeps
  others from reading theirs, and the places for these answers take less memory.

### Fixed
- The page of a text whose row in the database another version of the app wrote is written again (#51).
