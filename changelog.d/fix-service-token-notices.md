### Changed
- Creating a service account or changing its role needs a browser session that has just confirmed itself, like making a token: a
  higher role wakes tokens that slept. API tokens and the host command go on as before. The admin area asks for the
  confirmation. (#430)
- The mail and the account page name a token of a service account as what it is, and lead to the admin area instead of to the
  own tokens (`service_token_created`, `service_token_changed`). (#430)

### Fixed
- Who gives a service account a role that wakes its tokens is told by mail and on the account page, also when an API token of theirs
  did it. (#430)
- A notice that waited long for its place at the mail server is no longer taken a second time. (#430)
- A notice that could not be sent for an hour is counted (`stuffcloud_mail_deliveries_total{result="expired"}`) and logged. (#430)
- A notice is tried again when the database could not read the address, instead of counting as "no address". (#430)
