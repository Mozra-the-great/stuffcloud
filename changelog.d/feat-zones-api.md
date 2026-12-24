### Added
- Zones over the API: `GET /api/v1/zones` and `GET`, `PUT` and `DELETE /api/v1/zones/{domain}` for admins and tokens with
  `admin:zones:read` or `admin:zones:write`, with `ETag`, dry run and the mark "managed as code". `meta` shows the site base and the names
  that the app address and other zones reserve. (#46)
- The host commands `stuffcloud-app zone list|get|put|delete`. (#46)
