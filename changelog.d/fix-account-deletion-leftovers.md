### Changed

- After a deletion the database file is rebuilt at most once an hour, because every request waits meanwhile: what is left of an
  account in the free space of the file goes after about 10 minutes, or up to about 70 when another account was deleted shortly
  before (#438).
- The `ETag` of a service account contains its number: one read before a deletion does not fit a new one with the same name and
  role (#438).

### Fixed

- The rebuild of the database file, after a deletion or a rewrap of the secrets, no longer needs memory of the size of the database.
  Its copy is a temporary file next to the database (#438).
- When another program keeps the database open, only the write-ahead log is tried again, not the whole rebuild, and a warning in the
  log says so (#438).
- Whoever deletes an account no longer learns from the answer that somebody else invited its address; an admin still does (#438).
- A login that is running while its account is deleted no longer leaves its client address under the old login name (#438).
