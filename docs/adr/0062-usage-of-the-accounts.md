# ADR 0062: Everybody sees what their sites use, and an admin sees it for all accounts

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50), "usage display in the user dashboard and admin overview"

## Context

- The limits of an account (ADR 0053, ADR 0061) are only of use to its owner when the owner sees what uses them up. The numbers are there
  (`GET /api/v1/account/limits`, `GET /api/v1/hosting`, `GET /api/v1/sites`), but no page shows them.
- An admin could ask for each account alone. Who fills the disk, and how full it is, nobody could see but the operator on the host.

## Decision

1. **The owner has a page**, `/account/usage`: the storage and the number of sites with their limits, what one site may have, and for each site the size and
   the files of the published and of the new version. It reads the three routes above; there is no new one.
2. **`GET /api/v1/admin/usage` lists all accounts**, persons and programs, the most storage first and by login name where that is the same. An
   entry is the document of the limits of the account (ADR 0053) with `meta.in_effect` and `meta.used`, so it can be changed and sent
   to `/admin/users/{login}/limits`.
3. **The order is the only one.** Who uses the most is the question; an account by its name is on the page of the accounts. The list comes in pages, and the cursor has the
   storage and the login name of the last account. What an account uses changes meanwhile, so an account can be on two pages or on none. That is said, and
   not prevented: a copy of the list for each reader would cost more than it is worth.
4. **The numbers are counted when they are asked for**, from what the sites have stored (ADR 0056), as the limit counts them. Nothing new is stored that could be wrong.
5. **`GET /api/v1/admin/usage/disk` says what the disk has left**, what uploads leave of it (ADR 0057, addendum), and whether they are refused at the moment
   (`nearly_full`). It is a route of its own, because it asks the file system: a slow disk holds up no list. A disk that does not answer gives no number and no error.
6. **Both need `admin:users:read`**, like the accounts themselves. They show no names of sites and no files; those need the right for zones (ADR 0057).
7. **On the host** the commands are `usage list` and `usage disk`. The second one asks the file system for the directory and does not open the store: that belongs to the running
   app. It needs the variables of the app, `STUFFCLOUD_SITES_DIR` and `STUFFCLOUD_SITES_RESERVE_MB`.

## Consequences

- Positive: the admin page offers the limits next to the numbers, so the way from "who fills the disk" to a change is one step.
- Negative: the list adds up all sites for each page. With some thousand sites that is a matter of milliseconds.
- Negative: the free space is that of the whole file system. What else is on it, nobody says here.

## Alternatives considered

- **The usage as a column in the list of the accounts** (`/admin/users`): that list is by name and only has persons.
- **The free space in the metrics only**: the operator has it there from the host already, an admin has not.
- **The size of the sites measured on the disk**: slow with many files, and not what the limit compares.

## Links

- SPEC sections 8.4 and 10; ADR 0053, ADR 0056, ADR 0057, ADR 0061.
