### Added
- Write-only secrets (#152): the SMTP password can be entered through the API (`{"value": "..."}`). It is
  stored encrypted (XChaCha20-Poly1305) under a key that only the deployment has
  (`STUFFCLOUD_SECRETS_KEY_FILE`) and is never returned. Without a key only references work, as before.
- `GET /api/v1/admin/secrets`, `POST /api/v1/admin/secrets/rewrap` and `stuffcloud-app secrets
  generate-key|status|rewrap`: see which stored secrets can be used, and replace the key without
  entering them again (#152).
- The metric `stuffcloud_secrets_unavailable` and the problems `secrets-not-configured` and
  `secret-needs-reentry` (#152).

### Changed
- `GET /api/v1/features` says `mail: false` when the stored SMTP password cannot be opened with the
  secrets key (#152).
