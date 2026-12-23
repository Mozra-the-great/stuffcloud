#!/usr/bin/env python3
"""Changelog fragments: check them on every pull request, fold them into CHANGELOG.md at a release.

An entry at the top of `[Unreleased]` conflicts with the entry of every other open pull
request. So a pull request adds a file of its own, `changelog.d/<branch>.md`, and leaves
CHANGELOG.md alone; new files never conflict. The release collects them. Format and rules:
changelog.d/README.md.

    python3 scripts/ci/changelog.py check                      # every fragment parses
    python3 scripts/ci/changelog.py check --base origin/main   # and the rules of a pull request
    python3 scripts/ci/changelog.py collect --dry-run          # print what is unreleased
    python3 scripts/ci/changelog.py collect                    # fold in, delete the fragments

Exit codes: 0 fine, 1 a rule is broken, 2 the check itself could not run. Standard library only
(Python 3.11+).
"""
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
CHANGELOG = "CHANGELOG.md"
FRAGMENT_DIR = "changelog.d"
README = "README.md"
UNRELEASED = "## [Unreleased]"

# The headings of CHANGELOG.md, in the order a new one is placed in.
HEADINGS = ("Added", "Changed", "Removed", "Fixed")
TITLES = {f"### {heading}": heading for heading in HEADINGS}

FILE_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*\.md")
NOT_IN_A_FILE_NAME = re.compile(r"[^A-Za-z0-9._-]+")
SKIP = "skip:"
# `#123`, also in `(#123)` and `[#123](...)`. Not `other-repo#123`, a link anchor or `&#64;`.
REFERENCE = re.compile(r"(?<![\w/&])#[1-9][0-9]*\b")

# Dependency bumps have no entry. The other two collect the fragments and correct old entries.
EXEMPT_BRANCHES = ("dependabot/", "chore/changelog-", "chore/release-")

CHECK_HELP = "every fragment parses; with --base also the rules of a pull request"
BASE_HELP = "compare HEAD with this commit (from their merge base), e.g. origin/main"
BRANCH_HELP = "branch of the pull request (default: the current branch)"
COLLECT_HELP = "fold the fragments into CHANGELOG.md and delete them"
DRY_RUN_HELP = "only print the resulting [Unreleased] section"


class FragmentError(Exception):
    """A fragment does not follow the format."""


class ChangelogError(Exception):
    """The command cannot run: CHANGELOG.md or the git history is not as expected."""


@dataclass(frozen=True)
class Fragment:
    """The lines of each heading; no heading at all for a `skip:` fragment."""

    name: str
    entries: Mapping[str, tuple[str, ...]]


def parse(name: str, text: str) -> Fragment:
    if not FILE_NAME.fullmatch(name):
        raise FragmentError("a file name has only letters, digits, `.`, `_` and `-`, and ends in .md")
    numbered = [(number, line.rstrip()) for number, line in enumerate(text.split("\n"), 1)]
    lines = [(number, line) for number, line in numbered if line]
    if not lines:
        raise FragmentError("empty; write an entry or `skip: <reason>`")
    if any(line.startswith(SKIP) for _, line in lines):
        if len(lines) > 1 or lines[0][1] == SKIP:
            raise FragmentError("a skip fragment is the single line `skip: <reason>`")
        return Fragment(name, {})
    return Fragment(name, parse_entries(lines))


def parse_entries(lines: Sequence[tuple[int, str]]) -> dict[str, tuple[str, ...]]:
    # One list of bullets per heading; a bullet is its lines, each with its number.
    found: dict[str, list[list[tuple[int, str]]]] = {}
    bullets: list[list[tuple[int, str]]] | None = None
    for number, line in lines:
        if line in TITLES:
            if TITLES[line] in found:
                raise FragmentError(f"line {number}: `{line}` appears twice")
            bullets = found[TITLES[line]] = []
        elif line.startswith("#"):
            raise FragmentError(f"line {number}: {line!a} is not one of {', '.join(TITLES)}")
        elif bullets is None:
            raise FragmentError(f"line {number}: expected a heading ({', '.join(TITLES)}) before {line!a}")
        elif line.startswith("- "):
            bullets.append([(number, line)])
        elif line.startswith("  ") and bullets:
            bullets[-1].append((number, line))
        else:
            raise FragmentError(
                f"line {number}: expected a bullet `- ...` or a line indented by two spaces, got {line!a}"
            )
    for heading, of_heading in found.items():
        if not of_heading:
            raise FragmentError(f"`### {heading}` has no bullet")
        for bullet in of_heading:
            if not any(REFERENCE.search(line) for _, line in bullet):
                raise FragmentError(f"line {bullet[0][0]}: the bullet names no issue or pull request (`#123`)")
    return {heading: tuple(line for bullet in of for _, line in bullet) for heading, of in found.items()}


def fragment_names(root: Path) -> list[str]:
    """Everything in changelog.d/ but its README, by name: the order of the collection."""
    return sorted(path.name for path in (root / FRAGMENT_DIR).iterdir() if path.name != README)


def load(root: Path) -> tuple[list[Fragment], list[str]]:
    """The fragments that parse, and what is wrong with the others."""
    fragments: list[Fragment] = []
    problems: list[str] = []
    for name in fragment_names(root):
        path = root / FRAGMENT_DIR / name
        try:
            if not path.is_file():
                raise FragmentError("not a file")
            fragments.append(parse(name, path.read_bytes().decode()))
        except UnicodeDecodeError:
            problems.append(f"{FRAGMENT_DIR}/{name!a}: not UTF-8")
        except FragmentError as err:
            problems.append(f"{FRAGMENT_DIR}/{name!a}: {err}")
    return fragments, problems


def git(root: Path, *args: str) -> str:
    try:
        done = subprocess.run(["git", "-C", str(root), *args], check=True, capture_output=True)
    except subprocess.CalledProcessError as err:
        raise ChangelogError(f"git {args[0]} failed: {os.fsdecode(err.stderr).strip()}") from err
    return os.fsdecode(done.stdout)


def changed_files(root: Path, base: str) -> set[str]:
    """What HEAD changed since its merge base with `base`; a rename is both of its paths.

    git fails when the checkout is too shallow to know the merge base, and so does the check."""
    return set(git(root, "diff", "--name-only", "--no-renames", "-z", f"{base}...HEAD").split("\0"))


def suggested_file(branch: str) -> str:
    return f"{FRAGMENT_DIR}/{NOT_IN_A_FILE_NAME.sub('-', branch)}.md"


def pull_request_problems(root: Path, base: str, branch: str) -> list[str]:
    if branch.startswith(EXEMPT_BRANCHES):
        return []
    changed = changed_files(root, base)
    problems: list[str] = []
    if CHANGELOG in changed:
        problems.append(
            f"{CHANGELOG} is edited directly: move the entry to {suggested_file(branch)} ({FRAGMENT_DIR}/{README})"
        )
    if not any(f"{FRAGMENT_DIR}/{name}" in changed for name in fragment_names(root)):
        problems.append(
            f"no changelog fragment: add {suggested_file(branch)} with an entry or `skip: <reason>` "
            f"({FRAGMENT_DIR}/{README})"
        )
    return problems


def section_bounds(lines: Sequence[str]) -> tuple[int, int]:
    """First line after the `[Unreleased]` heading, and the line of the next version (or the end)."""
    if lines.count(UNRELEASED) != 1:
        raise ChangelogError(f"{CHANGELOG} needs exactly one line `{UNRELEASED}`")
    start = lines.index(UNRELEASED) + 1
    end = next((i for i in range(start, len(lines)) if lines[i].startswith("## ")), len(lines))
    return start, end


def add_entries(section: list[str], heading: str, entries: Sequence[str]) -> list[str]:
    """Put `entries` first under `heading`, which is created in its place if it is missing."""
    title = f"### {heading}"
    if title in section:
        at = section.index(title) + 1
        return [*section[:at], *entries, *section[at:]]
    later = [f"### {other}" for other in HEADINGS[HEADINGS.index(heading) :]]
    for at, line in enumerate(section):
        if line in later:
            return [*section[:at], title, *entries, "", *section[at:]]
    while section and not section[-1]:
        section = section[:-1]
    return [*section, "", title, *entries, ""]


def fold(section: list[str], fragments: Sequence[Fragment]) -> list[str]:
    for heading in HEADINGS:
        entries = [line for fragment in fragments for line in fragment.entries.get(heading, ())]
        if entries:
            section = add_entries(section, heading, entries)
    return section


def report(problems: Sequence[str]) -> int:
    for problem in problems:
        print(f"::error::{problem}")
    return 1 if problems else 0


def run_check(root: Path, base: str | None, branch: str | None) -> int:
    fragments, problems = load(root)
    if base is not None:
        if branch is None:
            branch = git(root, "branch", "--show-current").strip()
        problems += pull_request_problems(root, base, branch)
    if not problems:
        print(f"OK: {len(fragments)} changelog fragment(s).")
    return report(problems)


def run_collect(root: Path, dry_run: bool) -> int:
    """Nothing is written or deleted while a fragment or CHANGELOG.md is not as expected."""
    fragments, problems = load(root)
    if problems:
        return report(problems)
    path = root / CHANGELOG
    lines = path.read_bytes().decode().split("\n")
    start, end = section_bounds(lines)
    section = fold(lines[start:end], fragments)
    if dry_run:
        print("\n".join([UNRELEASED, *section]))
        return 0
    path.write_bytes("\n".join([*lines[:start], *section, *lines[end:]]).encode())
    for fragment in fragments:
        (root / FRAGMENT_DIR / fragment.name).unlink()
    print(f"Collected {len(fragments)} changelog fragment(s) into {CHANGELOG}.")
    return 0


def parse_args(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check", help=CHECK_HELP)
    check.add_argument("--base", help=BASE_HELP)
    check.add_argument("--branch", help=BRANCH_HELP)
    collect = commands.add_parser("collect", help=COLLECT_HELP)
    collect.add_argument("--dry-run", action="store_true", help=DRY_RUN_HELP)
    return parser.parse_args(argv)


def main(argv: Sequence[str], root: Path = REPO) -> int:
    args = parse_args(argv)
    try:
        if args.command == "check":
            return run_check(root, args.base, args.branch)
        return run_collect(root, args.dry_run)
    except ChangelogError as err:
        print(f"error: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    # The entries are UTF-8 whatever the console is set to (Windows).
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main(sys.argv[1:]))
