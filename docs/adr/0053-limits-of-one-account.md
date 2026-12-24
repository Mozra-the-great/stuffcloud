# ADR 0053: An admin can give one account limits of its own

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#46](https://github.com/Mozra-the-great/stuffcloud/issues/46), decision of the owner (SF53)
- Supersedes in part [ADR 0047](0047-zones-and-names-of-sites.md): point 3 of its addendum for #457, where the number of the settings group
  `quotas` was the limit of every account

## Context

- ADR 0047 gives every account the same limit of names of sites, 100, from the settings group `quotas`. SPEC 8.4 wants the number to be
  extendable per user.
- One person may need more than the others, and another one should have fewer or none, without a change for everybody.

## Decision

1. **The limit of the instance stays 100, and an admin can give one account more or less.** The own limits of an account are a resource,
   `GET`/`PUT /api/v1/admin/users/{login}/limits`, `stuffcloud-app limits get|put <login>`, for persons and service accounts, admins included.
   Every account has it, so there is no `DELETE`: `"sites": null` takes the own value away. Permissions `admin:users:read` and
   `admin:users:write`. No step-up: it is a number, not a right, and a token can set it like other configuration.
2. **Without a value the account follows the settings group `quotas`**, also when that changes later. A value counts instead of it, in both
   directions, and does not follow it.
3. **0 to 100000. 0 is allowed here**, unlike in the group: it means that this account makes no new site, which the hosting roles of a zone
   cannot say about one person. In the group it would switch hosting off for everybody, and zones have a switch for that.
4. **A limit deletes nothing.** It is looked at in the transaction that makes a site. An account above its limit keeps everything and
   makes nothing new until it is below it. The names held for it count, as in the group; it can take one of them back when it is exactly
   at its limit, but not above it, and not with 0.
5. **The entity tag stands for the own values only.** What is used and what the instance says are in `meta`; a new site or a changed group
   does not get in the way of a write.
6. **The owner sees what applies and what is used** (`GET /api/v1/account/limits`, `account:read`, and the account page). It is a route of
   its own, so a settings group that cannot be read does not break `GET /account`. The copy of the account has the own values, and the privacy
   page says that they are stored. The audit row (`user.site_limit_changed`) has the number before and after, or `instance`.

## Consequences

- Positive: an exception for one account needs no change for the others. The other limits of SPEC 8.4 that are adjustable (size, files,
  storage) become further nullable fields of the same document and columns of the same table (`account_limits`), and further numbers in
  `in_effect` and `used`.
- Negative: a new number in `quotas` does not reach the accounts with a value of their own; an admin has to look at those one by one.

## Open points

None.

## Alternatives considered

- **Only the number of the instance**: whoever needs more makes the limit useless for everybody else.
- **A field of the account resource** (`/admin/users/{login}`): a write of it needs a step-up because it carries the role, and service
  accounts are another resource.
- **An addition to the instance's number instead of a value of its own**: it would move with the group, but nobody could read off what
  applies, and 0 could not be said.

## Links

- SPEC sections 5.3 and 8.4; ADR 0045 (the copy of an account), ADR 0047.
