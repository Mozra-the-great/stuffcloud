### Added
- Passwords that are easy to guess are refused without a file of the operator: a common word, a name of the account, the
  instance or the site, rows of keys, repetitions and dates, with a few more characters. This holds for sign-up, invitation,
  reset, change, the first admin and the passwords of sites. Hardly any passphrase of three words is refused, and existing passwords go on working. The file
  of `STUFFCLOUD_PASSWORD_BLOCKLIST_FILE` adds to it. (#513)
### Changed
- The password in the variables of the first admin is compared with the list of the operator only until that account is made,
  because later starts ignore these variables. (#513)
