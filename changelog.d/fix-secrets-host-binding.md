### Changed
- The stored SMTP password is bound to `security` as well as to `host` and `port`: a write that keeps it
  and changes one of them is refused with `secret-needs-reentry` (#366).
- Stored secrets have a new format, and the stored length no longer tells the length of a password of up to
  255 bytes. Secrets stored by a development version have to be entered again, and authenticator apps set up
  again; the app starts and says so (#366).

### Fixed
- A mail server that is changed directly in the database no longer gets the stored SMTP password: mail is
  off, and the status, the metrics and the log say so (#366).
- `secrets rewrap` counts secrets as failed when a new key has the id of the old one and does not open them,
  the ones of authenticator apps included; it reported success before (#366).
- A secret or a key that was put into a `_FILE` variable in place of a path no longer appears in the log or
  in an error message; the message names the variable (#366).
