### Fixed
- Storage of hosted sites (#468, addendum to ADR 0048): where a site cannot be replaced in one step, discarding the draft after a
  publish that failed no longer deletes the version that was served. A file is no longer refused at the limit because
  another one of the same draft has just been stored. Discarding a draft no longer reports what others left in the trash. A
  site that is taken offline while its files are listed is listed as it was. What is remembered about drafts nobody uses is
  given up. Nothing uses the storage yet.
