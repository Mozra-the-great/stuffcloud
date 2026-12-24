### Changed
- CI: the mutation run of the JSON reader no longer runs the whole test suite for a third of its mutants. Two tests
  called the reader while their file loaded, and six mutants of the JSON5 white space were only noticed by an endless
  loop; each of these characters has a test now. (#381)
