### Added
- An admin can give one account, of a person or a program, its own limit for sites, more or less than the instance's, down to 0. `GET` and `PUT
  /api/v1/admin/users/{login}/limits`, `stuffcloud-app limits get|put <login>`, and "Limits" on the pages of the accounts. Without
  one the account follows the settings group `quotas`. A lower limit deletes nothing. (#46)
- The account page shows how many sites the account has and can have (`GET /api/v1/account/limits`). (#46)
