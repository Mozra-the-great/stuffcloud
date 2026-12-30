# ADR 0056: The life of a site: its states, its end, and what a crash leaves

- Status: Partly superseded by [ADR 0078](0078-sites-without-the-right-to-host.md) (the site of an owner who may not host any more goes offline after seven days)
- Date: 2026-12-24
- Decided in: issue [#49](https://github.com/Mozra-the-great/stuffcloud/issues/49), part 1. The owner confirmed the defaults of decision 5, which an
  admin can change, and decision 8 on 2026-12-24
- Fills the open point of [ADR 0055](0055-only-names-that-were-in-use-are-held.md) (`note_published`) and the one about expiry of
  [ADR 0050](0050-routes-follow-the-database.md)

## Context

- A site had a name and a visibility. The store ([ADR 0048](0048-filesystem-storage.md)) can hold drafts and publish them, and Caddy serves
  what has a route file ([ADR 0050](0050-routes-follow-the-database.md)). Nothing said which site is ready to be seen, when it ends, or whose files still lie there.
- The database and the store cannot change in one step. A crash between them must neither show a draft, nor lose a version, nor leave files that
  nobody knows of.
- "The draft is gone" means that the publish has happened only if somebody was about to publish it (ADR 0049, addenda).
- A deletion after the end of a site is for good, and computers start with a wrong clock now and then.

## Decision

1. **A site is in one of four states**: `draft` (never published), `published`, `expired`, `unpublished` (taken offline by somebody). Deleted is no
   state: the row is gone. **Only a published site has a route file**, whatever lies in the store; it is one more condition of the query that knows what is
   served.

   ```
   draft ──publish──► published ──its end──► expired ──grace over──► deleted
                       │  ▲  ▲                 │
             take down │  │  └──── new end ────┘
                       ▼  │ put up, or a new version
                      unpublished ──grace over──► deleted
   ```

   The rules are a function without I/O, `core::site_state`. The database asks it with the row as it is in the transaction of the write, and writes the
   state, the times and the audit row together. An event that changes nothing writes nothing.
2. **A new version is a row of its own** (`site_drafts`, one at most for each site), so the published version stays online until the new one has replaced
   it. The row has the id of the draft, written before the store makes it.
3. **The intention is written first.**
   - *Publish*: the version becomes `publishing`, then the store publishes, then the site is `published`. After a crash the publish is repeated for each version
     that is `publishing`. Only there a missing draft means "done". An end that was chosen with the version is written with it and is the end of the site
     only when the publish is finished, so one that fails leaves the site as it was. An end that somebody sets meanwhile counts instead.
   - *Delete*: the row of the site goes, and its files are written down in `site_removals` in the same transaction. The entry stays until the store has
     deleted them: first the draft, then the site, so that a publish that is still running can bring nothing back.
   - Whoever takes a site offline while a version is published is heard: the version goes into its place, and the site stays offline.
4. **The files stay where they are when a site goes offline**, by its end or by somebody. Only the route goes. The store has nothing to do then that could be cut
   off, and coming back is one write. So `unpublish` of the store is not used for this.
5. **The end.** 1 hour, 1 day, 7 days, 30 days, a date, or never. Never is for accounts only; the table refuses it for a site of nobody. It is counted from the moment
   somebody chooses it, and can be made earlier or later. The settings group `lifetimes` has the numbers:

   | Field | Default | Range |
   |---|---|---|
   | `default_lifetime`: what is offered first | `30d` | the presets and `permanent`; 30 days for an anonymous site when it is `permanent` |
   | `max_days`: the latest date | 365 | 30 to 3650, so the presets always work |
   | `grace_days`: how long a site is kept after its end | 7 | 1 to 90 |

   A lower maximum changes no site that has its end. When the group cannot be read, sites still end, and nothing is deleted or gets a new end.
6. **A new end brings an expired site back**, for as long as it exists. A site that somebody took offline stays offline until somebody puts it up, and ends and is deleted
   like the others.
7. **One wrong reading of the clock deletes nothing for good.**
   - A site ends when the clock of now has reached its end. A clock that is ahead takes sites offline too early. They do **not** come back by themselves when the clock is
     right: the app cannot tell this from a clock that is behind, which would open sites that are over. A new end brings them back.
   - The grace is not counted with the time of day but with a clock of its own (`grace_clock_*` in `instance_state`). It is moved by the pass that looks for what is
     due, forward only, by the time since the last pass and by one hour at most. A wrong reading costs an hour of the grace. A machine that was off, or a restored
     backup, deletes nothing at its first pass, and a site is kept longer rather than shorter.
   - A clock that is behind ends nothing, so sites stay up until it is right.
8. **While an account is disabled or a zone switched off, its sites end like all others, and none is deleted.** Being offline does not stop a lifetime that somebody chose, and
   what has ended meanwhile does not come back online with the account. But nobody could extend it, so the grace starts anew when the account or the zone is
   enabled.
9. **A name is not free before the files are gone**, for nobody, the last owner included. The answer is "taken", as for a held name. This is apart from the hold of
   ADR 0055, and lasts for moments. It outlives the zone and the account. A site that was never published has no files under its name, and frees it at once.
10. **The first time a site is online is written in the transaction that puts it online**, so its name is held by the rule of ADR 0055 from now on.
11. **A site is changed by its id**, which is never used again, so nobody who was the owner a moment ago hits the next site of that name.

## Consequences

- Positive: after a crash at any point two queries say what to repeat, and repeating is safe.
- Positive: every way to delete a site, also with its account, leaves the same list of files.
- Negative: an expired or offline site uses its space until it is deleted, and counts for the account.
- Negative: without the pass nothing ends and nothing is deleted. It runs in the app since [ADR 0057](0057-hosting-in-the-running-app.md).
- Negative: a clock far ahead takes every site with an end offline at once, and each needs a new end. Nothing is lost.
- Negative: when the store cannot delete files, the name stays taken. The list says since when.
- Sites from before this (nothing in the app could make one) become drafts: nobody is served something that no publish recorded.

## Open points

- Part 2 of #49: the routes, the commands, the pages (also one for the group `lifetimes`), the pass each minute, the clean-up of files and the start. Drafts that nobody
  touched for 7 days are dropped (decided by the owner); the list of drafts has the time.
  *Done with [ADR 0057](0057-hosting-in-the-running-app.md), and the page for `lifetimes` is `/admin/lifetimes`. The pages for owners are #58.*
- Part 3 of #49: the files of a deleted account. They are in `site_removals` already. After the last one of an account is gone, the traces in the file of the database are to be
  removed again ([ADR 0045](0045-export-and-deletion-of-an-account.md)), because the name of a site can be personal.
  *Done with [ADR 0058](0058-the-copy-of-an-account-has-the-files-of-its-sites.md).*
- [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50) compares the counted usage with limits.
- [#55](https://github.com/Mozra-the-great/stuffcloud/issues/55): a block by a moderator is a condition of its own next to the state, because the owner can put an
  `unpublished` site up again.
  *Done with [ADR 0082](0082-reports-about-sites.md).*

## Alternatives considered

- **Moving the files out of their place when a site ends** (`unpublish` of the store): a second line of defence, but one more step that a crash can cut off, for each site that
  ends, and a way back that can fail.
- **A state `publishing` of the site**: loses whether the old version is online.
- **A state `deleting`, with the row of the site kept**: every query about sites, names and limits would have to leave it out, and an account could not go before its files.
- **Counting the grace with the time of day**: a clock that is a month ahead for one pass deletes every expired site.
- **Bringing sites back when the clock turns out to be right**: see decision 7.
- **Stopping the lifetime while an account is disabled**: a site for one day would be online again after months.

## Addendum: who may change a site, and what is kept for whom (2026-12-24, #49)

A check of part 1 found these before anything used it. No decision above changes, except that 8 covers one more case.

- **A deletion goes by the id too** (decision 11). It went by the name: the owner of a site deletes it, somebody else gets the free name and publishes, and an older
  deletion that is still on its way hits the new site, for good. Every write takes the id, compares an entity tag that has the id in it when the caller
  sent one, and checks the owner in its own transaction. A call for the sites of everybody says so in its arguments.
- **An anonymous caller owns no site.** Before, "no account" was the owner of each anonymous site. A caller without an account cannot be passed to these calls
  any more, until there is a way to prove whose an anonymous site is ([#54](https://github.com/Mozra-the-great/stuffcloud/issues/54)).
- **Whoever drops a version says which one**, by the id of its draft. The clean-up also says since when nobody has used it. A version that was begun a moment ago is
  not dropped in the place of an old one.
- **The audit log names who stopped a publish.** Taking a site offline while its version is published has its row (`site.unpublished`), and the end of that publish has its
  own (`site.version_stored`), which does not say that the publisher took it offline. Dropping a version has one as well (`site.version_dropped`).
- **Who may not host in a zone any more** (another role, or no longer on the list) **is treated like the owner of a site in a zone that is switched off** (decision 8): the
  site goes on to its end, nothing is deleted for good while the owner could not extend it, and the grace starts anew with the right. A permanent site stays
  online until its owner or an admin takes it down. *Taking the sites offline at once* was weighed: a change of a role would take many sites away that nobody
  looked at. The owner of the instance has not confirmed this yet.
- **A row that cannot be read holds up no other site.** It is left out and named for the operator.

## Addendum: seven days instead of the end of the site (2026-12-29, #525)

The owner decided the open point of the addendum above. A site whose owner may not host it any more goes offline after seven days, permanent or not:
[ADR 0078](0078-sites-without-the-right-to-host.md). It is still true that nothing is deleted for that reason, and that the grace starts anew with the right.

## Links

- SPEC sections 5.3, 8.2 and 9; [hosting.md](../security/hosting.md) HT-08, HT-12, HT-15, HT-16; ADR 0047 to 0050, ADR 0055.
