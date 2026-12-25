### Fixed
- A test of the lock of the routes fails instead of waiting without an end when the time limit of the lock is broken, so the nightly
  mutation run can catch that mistake (#467).
