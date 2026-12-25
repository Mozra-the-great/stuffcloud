### Fixed
- A test of the storage no longer hangs for ever when a publish waits with a lock that the test needs next; it fails after 30 seconds. The nightly
  mutation run timed out on it (#372).
