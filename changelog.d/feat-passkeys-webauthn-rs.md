### Changed
- The answers of passkeys are checked with `webauthn-rs-core`, a library with an external audit, instead of
  `passkey-auth`. A second, strict reader of our own refuses what the library reads too generously. New
  passkeys use ES256 or RS256; Ed25519 is no longer offered. A passkey stored before keeps working, unless it
  uses Ed25519 or RSA with more than 2048 bits: remove it and add the device again. (#34)
- `deny.toml` allows `md5` and `sha1` below that library, where they come in unused, and nowhere else. (#34)
