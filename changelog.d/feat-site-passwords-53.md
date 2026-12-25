### Added
- A site can have a password (part of #53, part of #104, ADR 0063): `PUT` and `DELETE /api/v1/sites/{domain}/{name}/password`, and `stuffcloud-app site set-password|remove-password <id>` on the
  host. Visitors get in for 12 hours; a new password, also the same one again, ends that. It has 8 to 256 characters, is not the name of the site, is stored as an Argon2id hash and is never shown: sites, the audit log and the copy of an
  account say only that there is one. A site with a password is never served without the question for it, whatever step of a change fails.
- `app` writes the file that `edge` reads (`STUFFCLOUD_EDGE_DIR`, a directory of its own; part of #104): sites with a password and the keys of the cookie. The keys change every 7 days. `POST /api/v1/admin/pass-keys/replace` and
  `stuffcloud-app site replace-keys` make new ones at once, for example after a restore of the whole server. Without the variable no site can get a password, and nothing changes for an instance that has none.
- `edge` is in the dev stack, as a user of its own (#104). [docs/EDGE.md](docs/EDGE.md) says what an operator has to set up.
- The privacy page names the cookie of a site with a password (#53).
