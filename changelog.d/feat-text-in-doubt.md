### Changed
- While nobody can know whether a text that can be read once was read (after an older database was put back, or when the file of `edge` is lost), visitors get a page of its own (#53): the text is locked at the moment, and they should
  ask the person who sent it. So far they were told that it had been opened already. `stuffcloud-app site settle-texts read|unread` ends that as before.
- The file that `app` writes for `edge` has a new format (#53): update both. Until then `edge` answers 503 for sites with a password and texts that can be read once, and visitors give a password again afterwards (docs/EDGE.md, "Updating").
