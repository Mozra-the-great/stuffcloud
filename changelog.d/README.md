# Changelog fragments

A pull request writes its changelog entry into a file of its own in this directory and does
not touch `CHANGELOG.md`. An entry at the top of `[Unreleased]` conflicts with the entry of
every other open pull request, and CI does not even start on a pull request with a conflict;
new files never conflict. The release collects the files.

## Writing a fragment

The file is `changelog.d/<branch>.md`, the branch name with `/` replaced by `-`:
`feat/pdf-merge` becomes `feat-pdf-merge.md`.

```markdown
### Added
- PDF merge (T-99, #123): several files become one, in the browser.
  A longer entry continues on lines indented by two spaces.

### Fixed
- The page list keeps its place after a merge. (#124)
```

- Headings: `### Added`, `### Changed`, `### Removed` and `### Fixed`, each at most once, only those
  you need, in any order.
- Every bullet names its issue or pull request (`#123`). The number of the pull request is
  not known before it is opened; the issue is enough. Another repository's number
  (`other#123`) does not count.
- English, in the style of the entries in `CHANGELOG.md`. Blank lines are dropped.

A pull request with nothing to record (a typo, a change nobody sees) has a fragment with this
single line:

```markdown
skip: <reason>
```

Do not edit or delete a fragment that is already on `main`, except to repair it: to correct or
complete its entry, add a new fragment.

## The check

The step "Changelog fragments" of the job `repo-checks` (part of `build`) runs
`scripts/ci/changelog.py check`. Every fragment must parse, on every run. A pull request must also
add or change at least one fragment and must not edit `CHANGELOG.md`. These branches are
exempt from the last two rules:

- `dependabot/*`: a dependency bump has no entry, so it **never appears in the changelog on its
  own**. If users should know about one, write it into the fragment of another pull request.
- `chore/release-*` and `chore/changelog-*`: collecting the fragments, and correcting entries that
  are already in `CHANGELOG.md`.

Before you push (commit first, it compares commits):

```sh
python scripts/ci/changelog.py check --base origin/main
```

## Reading and collecting

```sh
python scripts/ci/changelog.py collect --dry-run   # print [Unreleased] with every fragment in it
python scripts/ci/changelog.py collect             # write it to CHANGELOG.md, delete the fragments
```

The entries go to the top of their heading under `[Unreleased]`, fragments in the order of their
file names, so the result depends on nothing but the files. A missing heading is created. Nothing is
written while a fragment is broken.

Fragments are often collected by a scheduled bot, for example every day. Here it is a step of the
release, done by hand (CONTRIBUTING.md, "Releasing"): a bot's pull request would need a token of
its own and a full CI run each time, and `--dry-run` shows what is unreleased at any moment. So
between two releases `[Unreleased]` in `CHANGELOG.md` is not complete.
