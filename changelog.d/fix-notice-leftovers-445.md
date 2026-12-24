### Added
- The audit log names each API token of a service account that a higher role wakes (`token.woken`), after the row of the role. (#445)

### Fixed
- The last mail to the owner of a deleted account says that service accounts and their API tokens stay and that an admin should look at
  them, when there are some to look at or a notice about such a token had not gone out yet. The server log warns too. (#445)
- After a step back to an older release, a change of a kind it does not know no longer stops the notices of all accounts, nor the list
  and the copy of its own. (#445)
- Setting up mail for the first time no longer reports older notices as expired, and while the stored SMTP password does not open they are
  reported at once instead of after the repair. (#445)
- Tests of the mailer no longer fail on a busy machine: they checked for a free place while the database step before it was still running. (#381)
