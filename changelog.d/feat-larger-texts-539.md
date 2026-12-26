### Added
- Larger texts (#539): an admin can allow up to 200 files and 10 MB for a text, in the settings group `texts`. The defaults stay 50 files, 1 MB
  each and 2 MB together. The memory that the server keeps for texts follows the setting, so only an instance with larger texts needs more: up to
  40 MB for each MB above 2.

### Changed
- A page shows 500 pictures at most and has a link to each one after them (#539).
- The image of the app sets `MALLOC_ARENA_MAX=2` (#539): the memory of the process stays close to what it uses, also after many large texts. Set it too
  when you run the app without the image.
- An account that needs very long to send its texts has to pause for up to five minutes (#539), like one that reads them slowly. So a few accounts cannot
  keep everybody else from storing texts.
- The largest body of `PUT .../text` follows the setting too (#539), so with less than the default it is smaller than before.

### Fixed
- When the settings of texts cannot be read, no text shows pictures, whatever is in them (#539).
- Only four requests of an account wait for a place to read a text (#539); the next one is answered with 429 at once.
- The pause after reading texts slowly is five minutes at most (#539).
- While others store texts, a large text whose page has to be written again does not stop the smaller ones behind it (#539).
