### Added
- `STUFFCLOUD_SITES_RESERVE_MB` (default 1000, `0` turns it off): what uploads and new versions leave free on the disk of the sites (#503). With less they
  are answered with `503`; publishing and deleting go on.
- `GET /api/v1/hosting` says how much of its storage an account uses (`storage_used_bytes`) and what a file or a directory counts (`entry_bytes`) (#503).

### Changed
- In the storage of an account every file and every directory counts 4,096 bytes on top of its content, so empty files are not free any more (#503). An
  account that is above its limit because of this keeps everything and cannot add to it.
- Changes of sites have a pace for each account (#503): 300 at once, then 2 a minute. Files have one of their own: 90,000 at once, then 10 a second.
  Taking a site offline, deleting it and dropping a version never wait. Beyond it the
  answer is `429`. Admins who act on the sites of others have none.
- An upload that sends less than 8 KiB a second after its first minute ends (#503).
- `STUFFCLOUD_ROUTES_DIR` must not overlap with the data directory or with `STUFFCLOUD_SITES_DIR`, or the start is refused (#503).

### Fixed
- Hosting (#503): somebody who deletes sites all the time no longer keeps the app from its other work on the files. A disk that gets full at the very end
  of an upload no longer gives back room that the file may use. What a client does wrong is no error in the log any more, and one kind of error does
  not hide another. A page of a list of files no longer reads the names of all files into memory.
