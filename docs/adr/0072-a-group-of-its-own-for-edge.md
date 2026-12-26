# ADR 0072: `edge` has a group of its own

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#104](https://github.com/Mozra-the-great/stuffcloud/issues/104), by the owner
- Supersedes the group in decision 8 of [ADR 0063](0063-the-password-of-a-site.md) and in decision 16 of [ADR 0060](0060-the-edge-process-and-its-file.md): both
  gave `edge` the group of `app`. The mode of the file (`0640`) and the user of its own stay

## Context

- `edge` is the only process of stuffcloud that the internet can reach. It reads one file, which `app` writes.
- With the group of `app` it could also have read the files and routes of the sites, which are for that group because Caddy reads them. Only the mounts kept it
  away from them.
- ADR 0063 rejected a third group because it seemed to need the setgid bit on the directory, which a named volume does not keep.

## Decision

1. **The group of the directory is the group of `edge`** (`65531` in the images). `app` gives every new file to it before the file has its name. Whoever owns a file may
   give it to a group that they are in, without root and without a setgid bit, so `app` has the group of `edge` as an additional one. There is no
   setting for the number: the directory says it, and a new named volume gets owner, group and `0750` from the image.
2. **Nothing else of `app` belongs to that group.** New files get the first group of `app`, so only what it gives away on purpose has the other one. The database stays
   `0600`, and so is the lock file of the routes now, which every user of the host could open and hold before.
3. **A directory that gets another group** is noticed by the next pass: the same file is written once more, with the same keys.
4. **When the group is missing, nothing opens, and the log says which one.** `edge` reads the file once at its start and names the groups of directory and file. `app`
   names the group that it is not in, and warns when the directory still belongs to its own.
5. **The hardening gate** refuses a service that has the group of a service with another user, a user without a group, and every additional group but that of `app`. `edge`
   shares neither user nor group with any other service.
6. **`/edge` in the image of `edge` belongs to root.** A new volume that `edge` starts with first would otherwise become its own, and it could write the file.

## Consequences

- Positive: a taken-over `edge` can read its own file and nothing else of `app`, even where a mount is wrong. Tests without root use a second group of whoever runs them
  (`tests/serving/test_site_passwords.py` looks at every file of the real `app`), and the dev stack looks at all four volumes with the user and group of `edge`.
- Negative: an instance that already has `edge` needs steps by hand ([EDGE.md](../EDGE.md), "Updating"). With some of them missing, sites with a password are closed. With none of
  them done everything runs on with the group of `app`, and only a warning of `app` at its start says so.
- Negative: `app` is in the group of `edge`. Today that gives `app` nothing that it did not have, because `edge` owns no files. Since [ADR 0074](0074-a-text-that-can-be-read-once.md) `edge` does: the
  marks of texts that were read, in `STUFFCLOUD_EDGE_MARKS_DIR` (owner `edge`, `0770`), which `app` takes away through this group.

## Open points

None.

## Alternatives considered

- **The setgid bit on the directory**: a named volume loses it (ADR 0063), and it is not needed.
- **A variable with the number of the group**: it would have to match the directory, which already says it.

## Links

- [EDGE.md](../EDGE.md), SPEC section 11, [ADR 0060](0060-the-edge-process-and-its-file.md), [ADR 0063](0063-the-password-of-a-site.md)
