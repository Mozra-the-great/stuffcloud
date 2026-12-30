# ADR 0047: Zones and the names of sites

- Status: Partly superseded by [ADR 0052](0052-what-stays-of-a-service-account-and-of-a-former-app-address.md) (decision 10 for service
  accounts; point 2 of the addendum for #457, the release of a former address of the app),
  [ADR 0053](0053-limits-of-one-account.md) (point 3 of that addendum: one limit for every account) and
  [ADR 0055](0055-only-names-that-were-in-use-are-held.md) (decision 9: only a name that was in use for a day is held; points 2 and 3 of that
  addendum: a wrong clock, a start that fails, held names below a former site base)
- Date: 2026-12-24
- Decided in: issue [#46](https://github.com/Mozra-the-great/stuffcloud/issues/46) (H-02)
- Builds on [ADR 0009](0009-zone-model-and-shared-domain-isolation.md) (what a zone is) and
  [ADR 0010](0010-api-first-and-configuration-as-code.md) (what a resource is); fills in how both are stored and checked.

## Context

- A zone is a resource like a settings group, but other rows hang on it: the accounts who may host, and the sites. Some writes would
  take the address of a site away or show it to nobody; SPEC 10.3 wants those refused with the list of the sites.
- A name decides who gets the visitors, bookmarks and stored data of an address. Two sites must never have one, no site may stand in
  the way of the app or of another zone, and a deleted name must not go to a stranger at once
  ([hosting.md](../security/hosting.md), HT-16, ZT-11).
- The site lifecycle (#49), content (#48) and the proxy (#47) come later. Names have to be right before them.

## Decision

1. **Zones have a table with a column per setting**, not a JSON document in `resources`. The entity tag is made from the document as it is
   read, so it follows a row that was changed outside the app, and the document repairs it.
2. **The site base is computed by the database** and unique there. A name is unique per zone, and the base of a zone cannot change while
   it has sites, so a name is unique per site base.
3. **The lists are sets.** `hosting_roles`, `hosting_accounts` and `reserved_names` are stored sorted; another order is no change.
4. **The allow-list holds accounts, not login names.** An unknown name is refused. An account that is deleted leaves the list, and
   whoever gets its login name later is not on it. A list that has become empty means nobody; only `null` means "the roles
   decide".
5. **A domain has two labels or more**, in lower case, as DNS has it (`xn--` allowed there, never in a name or sub-level), and at most 189
   characters with the sub-level, so every name fits in front. The last label starts with a letter, so an IP address is none.
6. **Derived names are not stored.** The label below a site base on the way to the app address or to another site base is computed when a
   name is checked. A zone is refused when its base would be the address of a site or lie below one; the app does not start on
   such an address.
7. **A write that would strand sites is refused** with their addresses and the reason, the first 100 and how many there are: a new
   sub-level, no public sites while there are some, a reserved name in use (also in the instance-wide group), a zone that takes the address of
   a site, and the deletion of a zone with sites. A dry run says the same. Switching a zone off and taking accounts or roles
   out of it is allowed: the sites stay with their owners.
8. **Who may host is decided in the transaction that writes**, by `core::hosting::may_host` with the zone and the account as stored
   then. The table itself refuses a site that is public, or has a chosen name, without an owner.
9. **A chosen name is held for 90 days after its site is deleted**, by address and not by zone: deleting a zone and making it again
   frees nothing. Its last owner can take it; when the account is gone, nobody can. A drawn name is not held: it practically
   never comes back.
10. **The sites of an account go with it**, in the same transaction, for persons and service accounts. The holds of its names lose
    the account and keep the name until they end.

## Consequences

- #49 adds states, expiry and content to `sites`, and has to remove the files of sites that a deletion takes.
- `dns_provider` is a name that nothing reads yet (#47). It is never repeated in an error, in case somebody puts the credential
  there.
- After the deletion of an account a name it chose stays in the database for up to 90 days, without a link to the account
  ([ACCOUNT-DATA.md](../ACCOUNT-DATA.md)). A hash would not hide it: names are easy to guess.
- Whoever may write zones can find out whether a login name exists, by putting it on a list. Those are admins and their tokens.
- An admin cannot free a held name before its end. If that is needed, it is a new operation with an audit row of its own.
- A zone that is a single label, such as a name that only the LAN knows, is refused.

## Alternatives considered

- **Zones as documents in `resources`**: no foreign keys to accounts and sites, and no unique site base; every rule would be code alone.
- **Moving the sites along with a new sub-level**: every link and every stored login on them breaks without a word to their owners.
- **Deleting a zone with its sites**: one request would take the content of everybody. Switching off does what is needed at once.
- **Holding every name, also drawn ones**: a table that grows with every anonymous upload, against a chance of 1 in 2^50.

## Links

- SPEC sections 5.2, 5.3 and 10.3; `docs/security/hosting.md` sections 4 and 5; issues #46, #47, #48, #49.

## Addendum 2026-12-24: what the check of the zones found (#457)

Fills gaps before sites can be uploaded (#49); no decision above changes, except that an admin can now free a held name, which the
consequences had left open.

1. **Settings that cannot be read are an error, not the defaults.** Creating a site reads the groups `reserved-names` and `quotas`. A
   document that only breaks a rule still counts with all it says, as `GET` shows it. One without the shape of the group stops new
   sites, and the start says so in the log, but the app runs: `GET` answers `unreadable-document` with the way out, `PUT` and `DELETE`
   work, a dry run shows an admin what is lost, and `stuffcloud-app settings get` prints the stored text. The instance-wide list takes built-in
   names, like the list of a zone, so a release that builds one in breaks no list.
2. **The app holds the names of its own former addresses for 90 days** (table `app_addresses`, one row per host). The app moves the end of
   the hold of its own address on when it starts and with every purge, so it ends by itself after the last use. The address
   that was in use last before a move gets its full 90 days from the first start at the new one, also when the app was off for longer
   or comes from an old backup.
   - Several moves: each address has its own hold. A move back: the app goes on with its row, the other address is held.
   - Two instances with different addresses on one database hold both, for as long as both run.
   - An address outside every zone is stored too; it counts as soon as a zone around it exists.
   - It is a derived name (`former_app` in `meta`), with the same rule as the app address: also a parent of the old address
     is reserved. It holds against everybody, admins too, and is not released by hand: it is the origin where admins were logged in.
   - The app cannot know an address it had before the first start with this version.
3. **An account has at most 100 names of sites**, settings group `quotas`, `sites_per_account`, 1 to 100000. Sites and held
   names count together, in all zones. The default is that of SPEC 8.4 for sites, and one number is enough: whoever deletes a site keeps its
   place for 90 days as the price of keeping its name. Drawn names are not held, so automation that makes and deletes many sites uses those. The limit
   is per account, for admins and service accounts too. A lower number deletes nothing.
4. **An admin can release a held name**: `GET /api/v1/zones/{domain}/held-names`, `DELETE .../held-names/{name}`,
   `stuffcloud-app zone held-names|release-name`, permissions `admin:zones:read` and `admin:zones:write`, no step-up, like every write of a
   zone. The audit row (`released`, kind `site-name`) has the address, because a hold has no id. The path is below the zone, because a name is
   only worth something while a zone has that site base.
5. **A zone may take a held name as its site base**, or lie below one, but the answer to the write and to its dry run says so (`held_name`).
   Refusing it would let a user block an admin's zones for 90 days.
6. **A taken name and a held one get one answer** (`NameTaken`), already in the store, so no route can tell strangers that a site was
   deleted lately.

Known and accepted: a dry run of a zone write names up to 100 sites that are in the way, so `admin:zones:write` shows addresses of sites
without another permission. So does `admin:settings:write`, through a dry run on the settings group `reserved-names`. The list of held names
shows the login names of their last owners to `admin:zones:read`. The host commands `zone put` and `zone delete` send no `If-Match`: they replace what is there, also what an
admin wrote a moment ago.

## Addendum 2026-12-30: names of blocked and reported sites (#55)

[ADR 0082](0082-reports-about-sites.md) adds an exception to decision 9 and to decision 3 of the addendum about held names. When a site is blocked, or
reports about it wait, its name is held for 90 days after the deletion, also a drawn one, and also when the site was never published. It is held for
nobody, so its last owner cannot take it either, and it does not count for the limit of the account. An admin can release it like every held name.
