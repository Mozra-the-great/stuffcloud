### Fixed
- CI: the nightly deep tests can pass again: three tests of the storage, the routes and the log fail after seconds instead of waiting
  for ever when the code they watch does nothing, so the mutation run counts such a mutant as caught, and the tests of the storage
  are clean under the lint `assert_is_empty` of the beta toolchain. (#372, #467)
- CI: Miri gets through the property tests of the hidden characters: they read each character class once, not once for every
  character. (#372)
