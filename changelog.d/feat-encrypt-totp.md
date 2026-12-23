### Added
- The secrets of authenticator apps (TOTP) are encrypted with the secrets key (`STUFFCLOUD_SECRETS_KEY_FILE`)
  and bound to their account. The first start with a key encrypts the existing ones and removes their plain
  text from the database file; `secrets rewrap` moves them to a new key. **Losing the key now locks people out
  of their authenticator app** until they use a recovery code or the operator runs `2fa-reset` (README) (#350).
- `secrets status` and `GET /api/v1/admin/secrets` show how these secrets are stored (`totp`), and a rewrap
  says whether old plain text may be left in the file (`plain_text_in_file`) (#350).
- The problem `second-factor-unavailable` (503): the server cannot check codes because its key is missing or
  another one. Nothing is counted, and a recovery code works; the sign-in page says so (#350).

### Changed
- Without a secrets key the app warns at every start that TOTP secrets are stored in plain text (#350).
- Deleted and replaced data is overwritten in the database file (`secure_delete`) (#350).
