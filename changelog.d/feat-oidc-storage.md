### Added

- The storage of logins through an OpenID provider (part of #36, ADR 0043): an account belongs to an issuer and a subject, never to
  a name or an address; the first login can make an account without a password; the groups of a login set the role by the same
  rules as an admin does, and the last usable admin keeps it; linking and unlinking end the other sessions, keep the last way to log
  in and are told by mail and on the account page. Nothing can be switched on yet.

### Changed

- An account without a password gets no reset link by mail; an admin or the operator can still issue one (#36).
