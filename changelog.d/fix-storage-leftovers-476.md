### Fixed
- Storage of hosted sites (#476, addenda to ADR 0048 and 0049): something foreign in the place of one site no longer stops the whole
  store. It starts, cleans up, changes all other sites and says which site is affected and what is in the way; a directory there
  no longer costs the old version. A version whose publish failed at the end is kept for the same 10 seconds as any other and goes
  only after the new one is on the disk. A repeated call that says that its work is done says so only when the disk knows
  it. Nothing uses the storage yet.
