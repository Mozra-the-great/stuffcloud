### Fixed
- The site name `openpgpkey` is reserved: mail programs ask that host for encryption keys, and under a wildcard DNS
  record a site of that name would answer them. If your own list (`reserved-names`) already has it, remove it
  there: built-in names are refused in that list. (#378)
- ADR 0018 names the Content-Security-Policy the PDF password tool needs: `connect-src blob:`, not
  `worker-src blob:`. (#378)
