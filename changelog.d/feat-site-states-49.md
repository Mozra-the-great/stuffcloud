### Added
- The life of a hosted site in the database: `draft`, `published`, `expired` and `unpublished`, a new version next to the one that is
  online, and what to repeat after a crash. Only a published site gets a route. No route or page makes sites yet. (#49)
- An end for sites: 1 hour, 1 day, 7 days, 30 days, a date, or never for the sites of accounts. A site that is over goes offline and is
  deleted after a grace, until which a new end brings it back. A wrong clock deletes nothing for good. (#49)
- Settings group `lifetimes`: the lifetime that is offered first, the latest end in days, and the days a site is kept after its
  end. (#49)
- The copy of an account has the state, the end and the size of its sites and of the versions not published yet. (#49)

### Changed
- Nobody gets the name of a deleted site before its files are gone, and from its first publish on the name of a site counts as used. (#49)
