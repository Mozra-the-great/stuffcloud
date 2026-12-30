### Added

- Visitors can report a site at `/.stuffcloud/report`, without an account and without a script, in German and English (#55). The page asks for a reason and an optional note, and for nothing about the sender.
- Moderators see what was reported in the admin area, with `GET /api/v1/admin/reports` and with `stuffcloud-app report list` (#55). They close a report with a note, or take the site down.
- A site that a moderator takes down is blocked: it stays offline whatever its owner does, until a moderator ends that (`/api/v1/admin/site-blocks`, `stuffcloud-app site-block`) (#55). Its owner sees that and since when. When it is deleted, or a site that a report is waiting about, nobody can take its name for 90 days, its owner neither; an admin can release it earlier.
- `STUFFCLOUD_EDGE_REPORTS_DIR` for `app` and `edge`: the directory in which `edge` leaves the reports (#55, docs/EDGE.md). Without it nobody can report a site.
- Metrics `stuffcloud_site_report_cases_open` and `stuffcloud_site_reports_stuck` (#55).
