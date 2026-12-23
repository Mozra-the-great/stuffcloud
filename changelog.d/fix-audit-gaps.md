### Added

- Refused step-ups, password changes with a wrong current password and refused new passkeys are in the audit log, at
  most once a minute per account and kind (ADR 0039, #375).
- An account can start an authenticator enrolment six times in a row; then it waits, at most a minute
  (`429` with `Retry-After`, #395).

### Changed

- A counter of a passkey that goes back is written to the audit log at most once a minute per account (#375).
- A resource that had been changed outside the app has the audit action `repaired` when it is replaced, and the log
  warns (#395).

### Fixed

- Enrolments that arrive at the same moment no longer pass the limit together (#395).
- Replacing or deleting a settings document that is unreadable in the database no longer answers 500 after it was
  done (#395).
- A second login step with an unknown or foreign passkey leaves a `login.failed` row (#375).
- The log says how many audit rows are missing when the failure is over, and also when too many accounts were refused
  within a minute (#395).
