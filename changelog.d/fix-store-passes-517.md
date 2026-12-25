### Fixed
- Hosting (#517): a dry run no longer starts a pass over the stored files, and the log has each line about a directory of sites that is refused once a minute.
  The storage also opens when the count of a version cannot be written or an unknown version cannot be deleted, and unused names become free
  again behind 100 sites that cannot be read.
