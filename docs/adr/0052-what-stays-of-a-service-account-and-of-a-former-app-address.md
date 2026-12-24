# ADR 0052: A service account with sites is not deleted, and an admin can release a former address of the app

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#46](https://github.com/Mozra-the-great/stuffcloud/issues/46), decisions of the owner (SF50, SF53)
- Supersedes in part [ADR 0047](0047-zones-and-names-of-sites.md): decision 10 for service accounts (their sites no longer go with them),
  and point 2 of its addendum for #457 (a former address of the app was not released by hand)

## Context

- ADR 0047 deleted the sites of every account together with it. Programs often publish sites that are meant to go on without them, so
  removing an old service account would take pages offline that nobody thought of.
- A former address of the app is held for 90 days, against everybody. The one who runs the instance may need the name earlier, for example
  for a site of their own at the old address. It is also the origin where admins were logged in, so giving it away must not happen by
  accident.

## Decision

1. **A service account is not deleted while it has sites.** The answer is the one of every write that sites are in the way of
   (`stranded-sites`, 409, reason `account_deleted`, the first 100 and how many there are), also for a dry run and on the host. Nothing is
   revoked then. Whoever wants to stop the program at once revokes its tokens; the account and its sites stay. A person is still deleted
   with the sites.
   - The check is in the transaction of the deletion. A site that is made at the same moment is found, or refused because its
     account is gone.
2. **An admin can release a former address of the app before its time, on purpose only.** It is in the list of the held names of a zone
   (`former_app`), with the same route and command as the name of a deleted site. Without `former_app=true` (`--former-app`) the answer is
   `former-app-address` (409), also for a dry run, and says what follows: whoever gets the name inherits the bookmarks and the saved passwords
   of the old app, and what browsers stored for it. The page has a question of its own for it. The audit row has the kind `app-address` and the host
   as key.
   - A name can lead to several former addresses (`old.example.org` and `a.old.example.org`): they go together, in every zone around them.
     When a deleted site had the name too, its hold goes with them.
   - **The address the app has is never released** (409 `conflict`), nor a name on the way to it: neither the configured one nor the one
     the running app has, which differ when the host command runs with a new configuration before the app does.
3. The names that a deleted account left are in the same list, without an owner, and are released like all others.

## Consequences

- Positive: no page goes offline because a program was tidied up. A mistaken or no longer needed hold does not last 90 days.
- Negative: deleting a service account takes two steps when it has sites.
- `admin:users:write` shows up to 100 addresses of sites of a service account through a refusal (known and accepted).
- The list of held names shows the login names of the last owners to `admin:zones:read` (known and accepted).
- With two instances at different addresses on one database, a released address of the other one is held again within ten minutes, as long
  as that one runs.

## Open points

None.

## Alternatives considered

- **Deleting the sites of a service account with it, as before**: one click takes content offline that others use.
- **Handing its sites to another account**: needs a way to move sites between accounts, which does not exist; it can come later without
  changing this.
- **No release of a former address of the app**: the safest, but the name is blocked for its own operator too.
- **Releasing it like any other name, without a confirmation**: the risk of the old origin would be easy to miss.

## Links

- SPEC sections 5.3 and 10.3; `docs/security/hosting.md` section 5; ADR 0009, ADR 0047.
