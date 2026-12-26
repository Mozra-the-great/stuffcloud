### Changed
- Every directory that is made for a file or comes out of an archive counts like a file for the pace of an account (90 000 at once,
  then 10 a second), because it costs the disk as much (#544).

### Fixed
- An archive that the quotas allow is no longer ended in the middle because the account sent too many files in a short time (#544). It
  is refused before anything of it is read, in a dry run too, with a `Retry-After` that is enough for it, or it goes through. What it takes beyond the pace has to be
  made up for before the next file or archive.
