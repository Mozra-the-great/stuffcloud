### Fixed
- Storage of hosted sites (#486, addenda to ADR 0048 and 0049): where a site cannot be replaced in one step, the old version is no longer
  deleted when somebody took the new one away; it is kept and reported until the new one is back or the site is removed. The
  steps for the operator (SPEC 11) no longer lead to moving a healthy site out of the store. The list of sites that need the operator
  also says when it could not be read. Written down before the publish of sites is built: an aborted request does not end a publish, and
  after an error or a restart the publish is repeated. Nothing uses the storage yet.
