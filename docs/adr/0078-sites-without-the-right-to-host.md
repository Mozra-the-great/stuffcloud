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
   from the first start on, with the reason `unknown`. A zone or role that this version cannot read changes nothing.
3. **The time is used up once.** When the right comes back the count stops, and when it is lost again it goes on with the rest. Only an owner who had the right for seven days in a row gets the whole time
   again. When nothing is left, the site is offline at once, and the dry run shows that time. So taking and giving cannot keep a site online without the right for more than seven days between two such stretches.
4. **With the right the site is online again** in the same moment, also after the end, if nothing else keeps it offline: its own end, a take-down, a disabled account, a zone that is switched off. If it had ended by itself meanwhile, the days
   until its deletion start again, as after enabling an account.
5. **A disabled account and a zone that is switched off are not a lost right.** They take the site offline by themselves, and the seven days run on meanwhile.
6. **The end is a time of day**, so it holds however long `app` did not run. A second clock counts only while `app` runs, at most an hour per look, and never backwards. It ends a period at the latest when it has counted the rest and one day more, so a start
   that was written with a clock far ahead keeps no site online for years.
7. **An end that came from a clock that was ahead is taken back**, but only when the time of day lies between the last look before that end and the end itself. A clock that is behind shows an earlier time, so it brings nothing back.
8. **Who is told.** The owner gets one mail when a new period starts, with the number of the sites and the first end, in German and English and without names of sites. There is none each time the count goes on, none for sites that are offline, and none
   for a disabled account. It waits in the database until the end, so a mailer that is set up later still sends it. The admin sees in the answer and the dry run of a zone and of a role how many published sites of how many accounts are concerned and when the first
   and the last go offline, and how many return. The list of all sites has the filter `hosting=allowed|lost`.
9. **The audit log** has a row for each site: `site.hosting_lost`, `site.hosting_ended`, `site.hosting_returned`, and `site.hosting_resumed` for decision 7.

## What holds, and what does not

| Case | What happens |
|---|---|
| `app` runs, the clock is right | Offline at the end, up to one minute late, never early |
| `app` is not running when the time is over | **The site stays online until `app` starts again**: Caddy goes on with the files it has. The start takes it offline before it does anything else. To end it earlier, stop Caddy as well |
| Restart | Start and end are in the database, so nothing starts again |
| The clock jumps ahead | The sites go offline early. They come back at the next look after the clock was put right, if the end was not reached meanwhile. If the true end passes while the clock is still ahead, they stay offline, which is right |
| The clock jumps back | A period that runs ends later by the time of day, at most when the running clock has counted the rest and one day. One that is over stays over |
| The right is lost while the clock is behind | The site goes offline early, by as much as the clock was behind. The owner sees the time in the API |
| The clock is ahead by seven days or more right after the right came back | The count is forgotten, and the next loss starts with seven days |
| A backup is restored | The count of the backup goes on. The first look compares the rights again |

## Consequences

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
