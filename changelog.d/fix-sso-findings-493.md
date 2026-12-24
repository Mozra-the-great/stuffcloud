### Changed
- Single sign-on: the settings page asks before it saves another issuer, with the number of accounts that lose the login through the provider. When
  it cannot find out, or somebody else changed the settings meanwhile, it writes nothing. (#493)
- Names of passkeys, the name of the login button, the sender of mails and its login, mapped groups and the texts of the operator refuse
  more characters that do not show, such as the Hangul filler and the empty Braille pattern. Soft hyphens and emoji stay possible, and what is
  stored is still shown. (#493)

### Fixed
- A name of the provider with invisible characters no longer looks like another one or like none: each of them is shown as a replacement
  character, and the checked address stands in for a name that has nothing else. (#493)
- When the provider does not name the account that was linked, the page says so and what to do. (#493)
- A way to the provider that was given up is over: an address of `/login/oidc` that somebody else sent is no longer taken for its end. (#493)
- The message with the name of the linked account goes when the session ends. (#493)
- Loading the page again while an account is being linked or a session confirmed says what is not certain. A tab that keeps no data says that it
  can do neither, before it goes to the provider. (#493)
- The account page links to the sign-in provider page below the last changes, also while single sign-on is off, and that page says that a link
  works again when the provider is switched on again. (#493)
