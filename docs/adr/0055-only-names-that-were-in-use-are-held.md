# ADR 0055: The name of a deleted site is held only when the site was published for a day

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#477](https://github.com/Mozra-the-great/stuffcloud/issues/477), point 1 is a decision of the owner
- Supersedes in part [ADR 0047](0047-zones-and-names-of-sites.md): decision 9 (every chosen name was held), and in its addendum for #457
  point 2 (how the hold of a former address of the app follows the clock, and when it starts) and point 3 (every held name counted for the limit)

## Context

- ADR 0047 holds each chosen name for 90 days after its site is deleted, so that nobody inherits the visitors, bookmarks and stored data
  of an address. The limit of names per account counts the held ones, so that nobody blocks names without an end.
- With open sign-up that limit could be avoided: make an account, take 100 names, delete the account, start again. The names lost their
  owner, stayed held for 90 days and counted for nobody.
- A name is worth protecting when somebody had time to link it. A site that never went online, or for an hour, has no visitors to inherit.
- The check that found this (#477) found more about holds: a wrong clock when the app moves ended the hold of its old address or made it last
  for years, a start that failed held an address too, and names below a former site base counted for the limit where nobody could see them.

## Decision

1. **A chosen name is held for 90 days only if its site was published at least 24 hours before the deletion.** Otherwise it is free at once,
   for everybody. One function says so (`core::zone::name_hold`), for every way a site goes: by its owner, with the account of its owner, or by
   whatever comes later (expiry, moderation).
2. **"Published" is one moment: the first time the site was published**, `sites.first_published_at`. It is written once
   (`Database::note_published`) and never moved or cleared:
   - **Any visibility counts.** An internal site is in use as well; its links and bookmarks are in the same browsers.
   - **A change counts for nothing**: new content, another visibility, being offline (by its owner, because the zone is switched off or the
     account disabled) neither starts the day anew nor stops it. Adding up the hours online would need a history of every
     switch, and protects no better: whoever wants to hold a name for bad reasons can leave a page up for a day.
   - **A site that was never published leaves no hold**, however old it is. [ADR 0082](0082-reports-about-sites.md) has the one exception: a site that is blocked or reported.
   - **A clock that jumped back**: when the deletion seems to come before the publication, nobody knows how long the site was in use, and the name is
     held. That errs on the side of the visitors, and no caller can bring it about.
3. **A name that is taken back keeps the hold it had.** The site notes the end of it (`sites.name_held_until`). When it is deleted before
   it earned a hold of its own, the old one goes on to its old end. Otherwise an owner who takes a name back and changes their mind would free an
   address that was in use for years.
4. **A held name counts for the limit of its account only while a zone has its site base.** After a change of the sub-level or the deletion of
   the zone nobody can see it on a list or release it, and nobody can take it either. It stays held, is in the copy of the account, and is
   listed and counts again when a zone has that base again. An account can be above its limit then, which deletes nothing.
5. **The hold of a former address of the app survives a wrong clock.** `app_addresses.last_seen` says when the app last ran there.
   - A move never brings the end of the hold forward. A clock that is behind leaves the end that the last run at the old address gave.
   - An end later than 90 days from now was given by a clock that was ahead. The running app cuts it, at its start and every ten minutes,
     unless the clock is before `last_seen`: then it is the clock of now that is wrong.
6. **The app holds its address only when it is up**, after it has the port and before it answers. A start that fails holds nothing.

## Consequences

- Positive: making and deleting accounts blocks no names any more, unless each of them has its sites online for a day first. Whoever tries a name
  and drops it gives it back at once, also for the limit.
- Positive: the owner can be told before a deletion whether the name stays (`Site::name_hold`).
- Negative: a site that is deleted on its first day can be followed by somebody else's at the same address. That is the point of the rule.
- Negative: with open sign-up, 100 names per account and day can still be blocked by accounts that publish sites and leave. It is slow, visible
  while it goes on, and an admin sees the names without an owner on the list of the zone and can release them.
- Negative: a clock that is ahead while the app runs still ends holds early, because the purge deletes what is over. The rules above are about the
  end that is written, not about the time that is read.
- Negative: an address that the app only ever had under a clock that was ahead keeps an end that is too late when the app moves on
  before the clock is right. An admin can release it ([ADR 0052](0052-what-stays-of-a-service-account-and-of-a-former-app-address.md)).
- A mistyped app address with which the app does start is held like any other, and can be released too.

## Open points

- [#49](https://github.com/Mozra-the-great/stuffcloud/issues/49) publishes sites and has to call `note_published`. Until then no
  site is published, so no name is held. No route makes sites yet either.
  *Done in the database with [ADR 0056](0056-the-life-of-a-site.md): the transaction that puts a site online writes it, and `note_published`
  is gone as a call of its own. Sites are made and published through the API since [ADR 0057](0057-hosting-in-the-running-app.md).*

## Alternatives considered

- **Counting held names without an owner against new accounts**: nobody knows whose they were, and a limit for everybody together would let
  one person stop all others.
- **Not deleting an account, or its places, for 90 days**: a deletion should delete ([ADR 0045](0045-export-and-deletion-of-an-account.md)).
- **Holding no name of a deleted account**: a stranger could take over addresses that were in use for years.
- **Adding up the time online**: see decision 2.
- **Listing and releasing names below former site bases**: needs a list that belongs to no zone, in the API, the CLI and the page, for names that
  nobody can take. It can come later without changing this.
- **Trusting the clock when it is behind, and cutting every end that is far ahead**: ends the hold of an address on a computer that starts
  in 1970, which is what decision 5 is about.

## Links

- SPEC sections 5.3 and 8.4; [hosting.md](../security/hosting.md) HT-16, section 5.1 and D5; ADR 0045, ADR 0052, ADR 0053.
