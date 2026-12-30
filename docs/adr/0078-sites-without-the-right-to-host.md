# ADR 0078: A site whose owner may no longer host it stays online for seven more days

- Status: Accepted
- Date: 2026-12-29
- Decided in: issue [#525](https://github.com/Mozra-the-great/stuffcloud/issues/525). The owner decided the seven days, the return and who is told on 2026-12-25;
  decisions 3, 5 and 8 are proposals of the pull request
- Supersedes one point of the addendum of [ADR 0056](0056-the-life-of-a-site.md) of 2026-12-24 ("Who may not host in a zone any more"): such a site no longer goes on to its end.
  What that point says about deletion stays

## Context

- A zone says who may host in it: roles, or a list of accounts. The rule was asked for a new site, an upload and a publish, and never again. A permanent site of an account that had lost the right
  stayed online for ever.
- Taking such sites offline at once was rejected in ADR 0056: one change of a role takes many sites away that nobody looked at.
- The right is lost and comes back in many ways: a write of the zone, a role given by an admin or on the host, the role from the groups of the OpenID provider at a login, the role of a service account.
  The next way will be written by somebody who does not think of this one.
- What is served is decided by the route files that `app` writes for Caddy ([ADR 0050](0050-routes-follow-the-database.md)). Nothing takes one away while `app` is not running.

## Decision

1. **Seven days, then offline with a reason of its own.** The state of the site stays `published`; `meta.hosting_lost` of the site says why (`zone`, `role` or `unknown`), since when, until when, and whether it is over.
   Nothing is deleted. The end of the site itself, its password, its edit link and its texts stay as they are. An owner without the right cannot upload, publish or extend, as before; taking down and
   deleting stay possible. An edit link stops with the seven days.
2. **The right is compared, not announced.** One function compares the rows of the table `hosting_periods` with what the zones and roles say. The writes of zones and roles call it in their own transaction, so their
   answers and dry runs can say what follows. The pass that runs every minute, and the start before anything is served, call it for all sites. So no way is missed, and sites from before this version get their seven days
   with the reason `unknown`. Such days, that no write has announced, begin only when `app` has run for an hour: a device without a battery clock has a wrong time until the network sets it, and
   days that began before would be over a moment later. A zone or role that this version cannot read changes nothing.
3. **The time is used up once.** When the right comes back the count stops, and when it is lost again it goes on with the rest. Only an owner who had the right for seven days in a row gets the whole time
   again. When nothing is left, the site is offline at once, and the dry run shows that time. So taking and giving cannot keep a site online without the right for more than seven days between two such stretches. If the right came back at a time that later turns out to lie in the future, the return counts from that later look on, and only what the running clock (decision 6) had counted
   is used up: time without `app` does not count then. Up to a minute in the future is no sign of a wrong clock, and the start corrects nothing, because its clock may not be set yet.
4. **With the right the site is online again** in the same moment, also after the end, if nothing else keeps it offline: its own end, a take-down, a disabled account, a zone that is switched off. If it had ended by itself meanwhile, the days
   until its deletion start again, as after enabling an account.
5. **A disabled account and a zone that is switched off are not a lost right.** They take the site offline by themselves, and the seven days run on meanwhile.
6. **The end is a time of day**, so it holds however long `app` did not run. A second clock counts only while `app` runs, at most an hour per look, and never backwards. It ends a period at the latest when it has counted the rest and one day more, so a start
   that was written with a clock far ahead keeps no site online for years. When a pass cannot write (a full disk), the routes leave out what is over by its end alone, until a pass succeeds.
7. **An end that came from a clock that was ahead is taken back**, but only when the time of day lies before the end and is possible: not before the last look before that end, and not before what the running clock has counted since the loss. The earlier of the two
   decides, because the look before can have been wrong as well.
8. **Who is told.** The owner gets one mail when a new period starts, with the number of the sites and the first end, in German and English and without names of sites. There is none each time the count goes on, none for sites that are offline, and none
   for a disabled account. It waits in the database until the end, so a mailer that is set up later still sends it. The admin sees in the answer and the dry run of a zone and of a role how many published sites of how many accounts are concerned and when the first
   and the last go offline, and how many return. The list of all sites has the filter `hosting=allowed|lost`.
9. **The audit log** has a row for each site: `site.hosting_lost`, `site.hosting_ended`, `site.hosting_returned`, and `site.hosting_resumed` for decision 7.

## What holds, and what does not

| Case | What happens |
|---|---|
| `app` runs, the clock is right | Offline at the end, up to one minute late, never early |
| `app` is not running when the time is over | **The site stays online until `app` starts again**: Caddy goes on with the files it has. The start takes it offline before it does anything else. To end it earlier, stop Caddy as well |
| Restart | Start, end and what was used up are in the database, so nothing starts again, also when the clock is wrong at the start |
| The clock jumps ahead | The sites go offline early. They come back at the first look after the clock was put right, also when it was ahead for many looks and the end lay between them, if the end was not reached meanwhile. Each wrong look can move the running clock by up to an hour, and the return can be late by that much. If the true end passes while the clock is still ahead, they stay offline, which is right |
| The clock jumps back | A period that runs ends later by the time of day, at most when the running clock has counted the rest and one day. One that is over stays over if `app` ran all the time. **If `app` was off for days before the end, a clock that is behind can bring the site back**: it looks the same as a clock that was ahead and is right again. That lasts until the end by the time of day, and at most until the running clock has counted the rest and one day |
| The clock is set within an hour after the start | No days that no write has announced begin before that, so they begin with the right time |
| The clock is set later than an hour after the start | These days begin with a time that is behind, and the site goes offline early, as in the next line |
| `app` never runs for a whole hour | These days never begin, and the site stays online. Days that a write has announced are not concerned |
| The right is lost by a write while the clock is behind | The site goes offline early, by as much as the clock was behind. The owner sees the time in the API. This is not closed: nobody can tell a clock that is put right from days without `app` |
| The right comes back while the clock is ahead | The first look with the right clock corrects the return and what was used up. Without such a look before the wrong time is reached, the owner has fewer days at the next loss |
| The right came back under a right clock, and then the clock is behind | A start with such a clock changes nothing. **When `app` runs with it for more than an hour**, the return is taken for one under a clock that was ahead: it counts from the wrong time, and once the clock is right the next loss can have seven whole days too early |
| The right comes back while the clock is behind | The return seems to be longer ago, so the next loss can have seven whole days too early |
| A pass cannot write | The keeper of the routes leaves out what is over at its next look, and the error is in the log. Only the running `app` knows of the failure, so a host command that writes the routes meanwhile can put such a site back until the keeper compares everything again, about a minute later |
| The clock is ahead by seven days or more right after the right came back | The count is forgotten, and the next loss starts with seven days |
| A backup is restored | The count of the backup goes on. The first look gives back what is right again, and what is lost is found after an hour |

## Consequences

- The count belongs to the site. An owner who has the right for a moment can delete a site and make it again, and it begins with the whole time. That takes the right each time, so nobody does it alone.
- Groups at the OpenID provider take effect at the next login of the person. Until then the role is the old one, and no days begin; an admin who wants it sooner changes the role here.
- A service account has no address, so nobody gets a mail about its sites. The admin sees them in the answer to the change and with `hosting=lost`.
- Demoting an account or tightening a zone has an effect after seven days without a further step. Who wants a site offline at once takes it down or disables the account.
- The table has a row only for a site whose owner lacks the right, and for up to seven days after it came back.
- Anonymous sites are not covered: they do not exist yet ([#54](https://github.com/Mozra-the-great/stuffcloud/issues/54)), and who may have them is a switch of its own.
- The page of the own sites does not exist yet ([#58](https://github.com/Mozra-the-great/stuffcloud/issues/58)). It takes what it shows from `meta.hosting_lost`.

## Alternatives

- **A new period with each loss**: two changes a week keep a site online for ever.
- **One period for the whole life of a site**: somebody who had the right for years again would lose the sites without notice.
- **Writing the change at each place that changes a right**, without the comparison: the first place that is forgotten leaves sites online for ever, and nobody notices.
- **A state of its own for the site**: the state before would have to be kept beside it to restore it, and every rule about states would need one more case.
- **Counting only the time that `app` runs**: with an `app` that is off every night the seven days would last two weeks.
- **Letting Caddy or `edge` check the end**: Caddy cannot compare a time in a route file, and sites without a password do not pass `edge`.

## Links

- SPEC sections 5.2, 8.2 and 9; [ADR 0047](0047-zones-and-names-of-sites.md), [ADR 0050](0050-routes-follow-the-database.md), [ADR 0055](0055-only-names-that-were-in-use-are-held.md), [ADR 0056](0056-the-life-of-a-site.md)
- `crates/core/src/hosting_period.rs`, `crates/db/src/hosting_periods.rs`
