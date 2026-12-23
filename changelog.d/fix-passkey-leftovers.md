### Changed
- The page that sets a new password from a reset link says that passkeys and the second factor stay, to remove
  a passkey you do not know, and whom to ask. (#400)

### Fixed
- One account can no longer push out the passkey registrations and confirmations of others: its sessions share 16
  open ones, and those of ended sessions are dropped. (#400)
- A stored passkey with a kind of key the server cannot check (Ed25519) is listed as not usable, does not count
  as the last way to log in, and its device can be added again. (#400)
