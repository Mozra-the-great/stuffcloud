### Changed
- Every directory that is made for a file or comes out of an archive counts like a file for the pace of an account (90 000 at once,
  then 10 a second), because it costs the disk as much, and so do the files of a text (#544). A text never waits for that pace,
  and what comes through edit links does not count for the account.

### Fixed
- An archive that the quotas allow is no longer ended in the middle because the account sent too many files in a short time (#544).
  The pace refuses it only before anything of it is read, in a dry run too, and `Retry-After` says when it begins. What an archive
  takes beyond the pace has to be made up for before the next file or archive, which can take hours after a very large one.
- An archive that is refused because of that pace, or because it finds no place, no longer counts as a change of a site (#544).
- A clock of the server that is set back no longer makes an account wait longer for its next file (#544).
