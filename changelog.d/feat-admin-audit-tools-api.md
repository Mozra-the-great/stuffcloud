### Added
- The audit log over the API and the command line (A-09, #39): `GET /api/v1/admin/audit` and `stuffcloud-app audit
  list`, newest first, with filters for actor, action, object, category and time. It needs the new permission
  `admin:audit:read` (admins; an existing API token does not have it) and shows internal ids only (ADR 0035). A request
  looks at 20,000 rows at most: a page can be short and still have a `next`.

### Changed
- Rows of the audit log are removed after 12 months (#39). `STUFFCLOUD_AUDIT_RETENTION_DAYS` (90 to 3650) changes
  that; it is no setting of the API, so nobody with an admin session can shorten it. **The first purge after the
  update removes older rows for good.**
