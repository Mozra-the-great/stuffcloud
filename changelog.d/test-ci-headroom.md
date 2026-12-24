### Changed
- CI: the end-to-end tests in Firefox run in two legs, `e2e (firefox-1)` and `e2e (firefox-2)`, because one came
  close to its limit of 20 minutes. A test holds that the legs run every spec in both browsers. (#381)
- The log line `listening` of the app names the address the socket has, so `STUFFCLOUD_LISTEN` can have the
  port 0 and the log says which port the system chose. (#381)

### Fixed
- Two tests that failed now and then: the process tests of the app let the system choose the port at the bind
  instead of looking for a free one before, and the test of the error correction level of the QR code waits for
  the picture of each choice. (#381)
