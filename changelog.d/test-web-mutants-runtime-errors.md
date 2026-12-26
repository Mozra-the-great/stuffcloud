### Fixed
- The mutation tests of the web part fail on a mutant that breaks the test runner (#553). Before, such a mutant was left out of the
  score and nobody noticed that no test had caught it. The ten that there were are caught by tests now.
