### Added
- An admin can give one account, of a person or a program, its own limits for storage and for the megabytes, files and folders of a site, besides the
  number of sites (#50): `GET` and `PUT /api/v1/admin/users/{login}/limits`, `stuffcloud-app limits get|put <login>`, and "Limits" on the pages of the accounts.
  With 0 megabytes the account sends no more files. A change holds at once and deletes nothing.
- `GET /api/v1/account/limits` and the limits for admins say how much storage an account uses and may use (#50).

### Changed
- The document of the limits of one account has five fields, and a `PUT` needs all of them; `null` follows the instance (#50).
- The form for the limits of one account has a field for each limit. An empty one follows the instance (#50).
