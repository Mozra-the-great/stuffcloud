### Added
- Admin area in the web app at `/admin`, linked from the account page of an admin: who can register, the mail server, reserved
  names, the longest life of admin API tokens and the season decoration. Each form has a preview (a dry run) and
  a reset to the default after a question, and asks for the password where the API wants a fresh one. When somebody else
  changed the setting in the meantime, both versions are shown and nothing is overwritten. (#39)
- The password of the mail server can be entered in the admin area, kept, replaced by a variable of the server or removed. It is
  never shown again, only since when it is set; without a key for secrets the field is off and says why. A page
  shows the keys and encrypts the stored secrets again with the active one. (#152)
