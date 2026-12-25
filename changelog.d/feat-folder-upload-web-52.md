### Added
- A page to upload to an own site, `/account/upload`: a folder, files or a ZIP archive, dropped or picked in a dialog, becomes a new version. The browser
  packs a folder in the background, shows how far it is, and can stop. Then the page shows what the site gets and which files were left out, and publishes it
  or throws it away. After a lost connection it looks at the site first, so nothing is sent or published twice. (#52)
- `archive-refused` has a `reason`: one word for what is wrong with the archive, for clients with texts of their own. (#52)

### Changed
- When an archive is refused because it could be read in two ways, the message says what helps: to compress the archives that are in it. (#52)

### Fixed
- An archive whose end has the largest possible number of entries or bytes, and no ZIP64 end, is refused: other programs look for the real number elsewhere. (#52)
