# ADR 0061: One account can have its own limits for storage and for the size of its sites

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50), "admin-adjustable and per-user override"
- Completes [ADR 0053](0053-limits-of-one-account.md) (the resource and its rules) and decision 6 of
  [ADR 0057](0057-hosting-in-the-running-app.md) (the limits of an upload), which left the exception for one account to #50

## Context

- ADR 0053 gives one account a limit of its own for the number of sites, and says that the other limits of SPEC 8.4 become further fields of the
  same document. With ADR 0057 the settings group `quotas` has these limits: storage, and megabytes, files and directories of a site.
- They are compared in several places: when room is reserved, in the store while it writes, at the publish, and when the app finishes
  a publish after a restart. An exception that one of them does not know would let files in that can never be published.

## Decision

1. **The document of ADR 0053 has a field for each limit**: `sites`, `storage_megabytes`, `site_megabytes`, `site_files`, `site_folders`. `null` follows
   the instance, also when that changes later. `PUT` has all of them, so nobody takes a limit away by not knowing it.
2. **One function puts the two together** (`AccountLimits::over`), and everything that compares something of an account asks for its result: an
   upload, a publish, also one that the app finishes by itself, the creation of a site, `GET /api/v1/hosting` and `GET /api/v1/account/limits`.
   A publish has the limits of the *owner* of the site, whoever or whatever carries it out.
3. **0 is allowed for `sites` and `storage_megabytes`**: the account makes no new site, or sends no more files. The limits of one site start at 1.
   A site that can have no file is of no use, and the other two say it better.
4. **A limit deletes nothing**, as before. An account above its limit keeps everything and adds nothing. A version whose files have arrived can be published
   when only the storage is lower now, because a publish needs no more room. One that is larger than *a site* may be is refused, as it is when the limit of the
   instance changes.
5. **A change holds at once**, for the next request. Nothing is kept in memory.
6. **What applies is said in bytes** (`meta.in_effect`: `storage_bytes`, `site_bytes`), next to what is used (`meta.used.storage_bytes`), as `GET /api/v1/hosting` does.
   What an admin sets is in megabytes, as in the group.
7. **Each number that changes has a row of its own in the audit log** with the number before and after, or `instance`: `user.site_limit_changed` as before,
   `user.storage_limit_changed`, `user.site_size_limit_changed`, `user.site_files_limit_changed`, `user.site_folders_limit_changed`. One row for all would need a
   text with five numbers, and nobody could filter for the storage.
8. **No step-up**, as decision 1 of ADR 0053 says. The group `quotas` raises the limits of *everybody* and needs none, so asking for one here would protect
   nothing, and `Requirement::StepUp` would keep API tokens out, which set limits like other configuration.

## Consequences

- Positive: an admin can give one account more room for a while, which is the way out for an account that is full and wants to send a smaller version (ADR 0057, addendum).
- Positive: the copy of an account and its deletion follow from the table `account_limits`, which has the new columns.
- Negative: clients that wrote `{"sites": 5}` have to send the other fields too. No release had the old document.
- Negative: the sum of what accounts may have can be more than the disk. The reserve (ADR 0057, addendum) is what protects the disk.

## Open points

- The numbers for anonymous sites (10 MB, 100 files) and limits for each address come with the routes that nobody needs an account for:
  [#54](https://github.com/Mozra-the-great/stuffcloud/issues/54) and, for reports, [#55](https://github.com/Mozra-the-great/stuffcloud/issues/55). Until then every
  write needs an account (ADR 0057, decision 8), so there is nothing to compare them with.

## Alternatives considered

- **A factor for one account** ("twice the usual"): the document could not say what applies, and 0 for one number and more for another could not be said.
- **Named plans** ("small", "large"): one more resource to manage, for instances with a handful of exceptions.
- **`DELETE` to go back to the defaults**: a second way to say what `null` says for each number.

## Links

- SPEC sections 5.3 and 8.4; ADR 0045 (the copy of an account), ADR 0053, ADR 0057.
