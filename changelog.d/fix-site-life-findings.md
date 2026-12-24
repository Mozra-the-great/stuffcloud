### Fixed
- What the check of the site states found, before anything uses them (#49): a site is deleted by its id and not by its name, so a
  late deletion cannot hit the next site of that name; an anonymous caller owns no site; dropping a new version names the version; the
  audit log says who stopped a publish and who dropped a version. The new actions have names in the admin area.
- A site whose owner may not host in its zone any more is kept after its end like one in a zone that is switched off, and a row that
  cannot be read no longer stops the end of all other sites. (#49)
