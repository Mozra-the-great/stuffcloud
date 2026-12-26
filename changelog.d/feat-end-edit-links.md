### Added
- Whoever resets the password or signs out everywhere can end all edit links of their texts with it (#51). It is a choice and off by default. API: `end_edit_links` in the body of
  `POST /api/v1/auth/password-reset`, and `?end_edit_links=true` for `DELETE /api/v1/auth/sessions`, whose answer counts them in `ended_edit_links`.

### Fixed
- At most 32 requests with an edit link wait for a text at once, those of all accounts together (#51). Before, accounts that work together could take all places for clients that are not logged in.
