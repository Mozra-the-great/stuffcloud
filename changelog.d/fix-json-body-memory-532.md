### Changed
- Every route has a limit of its own for the length of a JSON body, as much as its largest document needs (16 KiB for most, listed in
  `docs/api/permissions.md`). `STUFFCLOUD_MAX_BODY_BYTES` can only lower these limits; a value above them has no effect any more. (#532)
- A JSON document with a member that is there twice is refused (`422`). Before, the last one counted without a word. (#532)

### Fixed
- A JSON body no longer takes up to a hundred times its length in memory, which anybody could cause without a login. What is ignored
  or refused is never built, and a document has at most 5000 values. (#532)
- An error for a name, a scope or a tool that is not allowed shows at most 128 bytes of it, instead of all of it. (#532)
- A JSON body that breaks off, as when a client hangs up, is a bad request (`400`) and no longer `413`. (#532)
