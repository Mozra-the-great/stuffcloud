### Added

- Pages about the server, in the footer of every page, in German and English, without an account and readable offline: `/privacy`
  says what the software stores, why and for how long, what a deletion of an account leaves, and every cookie and entry in the browser; `/imprint` says who
  runs the server and where to report misuse. They are a template and no legal advice. (#42)
- The settings group `legal` for the operator's texts (`GET`, `PUT` and `DELETE /api/v1/settings/legal`, `settings ... legal` on the
  host, the bootstrap file) and the admin page "Imprint and privacy", which lists what is still missing. Plain text, empty by default. (#42)
- `GET /api/v1/features` has `retention`: how long this server keeps the audit log and a session. (#42)
- A checklist for operators, `docs/PRIVACY-AND-LEGAL.md`. (#42)
