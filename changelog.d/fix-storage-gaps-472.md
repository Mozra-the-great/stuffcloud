### Fixed
- Storage of hosted sites (#472, addendum to ADR 0049): where a site cannot be replaced in one step, the old version also survives when
  somebody deletes the directory of its site base while it is moved away, or puts something else in its place, and it is not
  thrown away before the new one is on the disk. Discarding a draft or removing a site again after an error says that it is done only
  when the disk knows it. Taking a site offline no longer waits until all the trash is deleted. Nothing uses the storage yet.
