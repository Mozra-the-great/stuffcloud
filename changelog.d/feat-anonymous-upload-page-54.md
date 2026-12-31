### Added
- Texts without an account (#54, ADR 0085): `GET` and `PUT /api/v1/anonymous-site/text` read and replace the text of a site with its key, and `GET /api/v1/anonymous-hosting` says how large it can be.
  They have a title and files, no pictures from elsewhere and no reading once, and everything else is as for each site without an account. There is no edit link: the key is the only secret.
- The setting `networks` in the group `anonymous-sites` (#54, ADR 0085): networks of the operator whose clients count as local for hosting without an account, for devices with a global IPv6 address or one of `100.64.0.0/10`.
  Empty by default, 16 at most, and none of the internet that is wider than /16 (IPv4) or /48 (IPv6).

### Changed
- `PUT /api/v1/settings/anonymous-sites` needs the field `networks` now, also in the declarative configuration (#54). A stored group from before goes on working.
