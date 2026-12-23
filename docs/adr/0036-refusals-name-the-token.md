# ADR 0036: The audit row of a refusal names the API token

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#383](https://github.com/Mozra-the-great/stuffcloud/issues/383) (security
  verification of refused token requests), [SPEC 10.4](../SPEC.md#104-tokens-and-service-accounts)
- Supersedes: the actor `user:<id>` in the row `access.denied` of a request with an API token: "Audit of
  refusals" in the authorisation addendum of [ADR 0005](0005-auth-model.md), point 5 of the addendum for
  #299 and point 1 of the addendum for #367 in [ADR 0023](0023-api-tokens.md). The limit of these rows, their
  kind and key, and the rows of sessions stay.

## Context

A refused request of an authenticated account leaves the row `access.denied`. It named the account only. When
a stolen token tries what it may not do, its owner sees that one of their tokens did, and not which one to
revoke. The rows of writes have named the token since #299.

## Decision

1. The actor of a refused request with an API token is `user:<id>/token:<token id>`, whether the guard or the
   write refused it. These are internal ids, nothing from the request.
2. A session stays `user:<id>`: the row leads to the account, whose sessions all end with "log out everywhere".
3. The limit stays one row a minute per account, permission and rule. It does not count per token, or
   somebody with many tokens could turn refusals into that many writes.

## Consequences

- Positive: the owner or an admin can revoke the right token from the audit log.
- Negative: a second token of the account that is refused for the same rule in the same minute is only
  counted (`stuffcloud_auth_rejections_total`), not named. It is named when it goes on.
- Rows from before keep the old form; whoever filters by actor compares the part before the `/`.

## Alternatives considered

- **Leave the actor and give the reason**: the reason of #299, "refusals are about the account", did not hold
  for the rules of #367, which are about the token that asks.
- **A limit per token**: see decision 3.

## Links

- `crates/app/src/access.rs` (`Refused`), tests in `crates/app/tests/integration/ended.rs` and `authz.rs`

## Addendum: a second token may never be named (2026-12-23, #395)

"It is named when it goes on" is not certain. The one row of a minute names the token that is refused first in
it. A token that is refused all the time can take every row, and another token of the account that is refused
by the same rule is then only counted. The decision stays, for the reason of decision 3: the first token is in the
log, and once it is revoked the next row names the other one. The test is
`a_token_that_is_refused_all_the_time_hides_another_one_of_the_account`.
