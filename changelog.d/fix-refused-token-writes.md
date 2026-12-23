### Fixed
- A write of API tokens or service accounts that is refused because the token lost a permission while the
  request ran is counted and audited too. The entry for #342 said so of every such write, but these ten
  routes left no trace. The refusal is also recorded when the client hangs up before the answer. (#354)
- A client that hangs up while its session is looked up, before a password or code is checked, no longer
  uses up an attempt. From the check on, hanging up counts as a failed attempt as before. (#354)
