### Added
- `ended` in the answer to a change of a role or state counts the password reset links that end (`reset_links`), and the
  page of the accounts names them. (#414)
### Changed
- A passkey that is refused after the right password has an audit row of its own that nothing holds back,
  `login.second_factor_passkey_failed`; the fifth wrong passkey or code ends the password step (ADR 0041). (#414)
### Fixed
- `service_accounts_to_check` names a service account whose token sleeps because its role was lowered, and one that is made at
  the same moment as the change. (#414)
- A second passkey of an account whose counter goes back in the same minute has its own audit row. (#414)
- Deleting a settings group that is marked as managed as code shows the end of the mark in the diff and writes
  `managed.cleared`. (#414)
