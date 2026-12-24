### Changed

- `DELETE /api/v1/account` needs `If-Match` with the `etag` of its dry run and answers `428` (`precondition-required`) without it (#453).
  The answer also counts the names of sites that stay held (`held_names`), and the page says so when there is no site any more.
- The page of the own data names sites, held names and hosting zones among what the copy contains (#453).

### Fixed

- A confirmed deletion could hit another account when somebody else had signed in in another tab of the same browser (#453). No write
  of the account pages and the admin area is sent for another account than the page shows any more, a sign-out neither; the page
  says who is signed in now and asks anew.
