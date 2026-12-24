### Added
- Storage for the files of hosted sites (H-04, #48, ADR 0048): the crate `crates/storage` with the trait `StorageBackend` and
  its file system implementation. Files are streamed into drafts under limits for bytes, files and directories; a publish
  replaces a site in one step, and a crash at any point leaves the whole old or the whole new version. Links, pipes and other
  things somebody else put into the store are never followed. Nothing uses it yet.
