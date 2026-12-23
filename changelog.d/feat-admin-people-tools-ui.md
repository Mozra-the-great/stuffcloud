### Added

- Admin area, "People" (`/admin/users`, #39): find the accounts of people by name, address, role and state, change a role, disable
  and enable. Before a change the page says what ends with it, that an account that was an admin gets reset links only from the
  host, and which service accounts stay and should be looked at (#399).
- Admin area, "Tools" (`/admin/tools`, #39): a switch for each tool. A tool that is off is missing from the list and the search and
  its address is unknown; a visitor who has it open can finish. The app draws at once with the last answer it knows, also offline,
  and then asks the server once (ADR 0038).

### Changed

- The performance budget of the shell script is 77 KiB instead of 76 (#39): the tools to show are known before the first drawing.
