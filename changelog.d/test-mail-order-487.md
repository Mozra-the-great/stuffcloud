### Fixed
- Five tests of the mailer took the mail they wait for to be the only one, and failed on a slow machine when the notice about a
  change of the account went out as well (#487). They now expect that notice or look for their own mail.
