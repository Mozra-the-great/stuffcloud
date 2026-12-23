#!/usr/bin/env python3
"""Unit tests for changelog.py (changelog fragments: the check of a pull request, the collection).

The collection rewrites CHANGELOG.md and deletes files, and the check is part of a required
job, so the format is pinned on both sides of every rule, with the exact message, and the
results of a collection as whole files. The rules that need git run on a temporary repository.

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import contextlib
import io
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import changelog  # noqa: E402

TITLES = "### Added, ### Changed, ### Removed, ### Fixed"
HEAD = "# Changelog\n\nIntro.\n\n"
RELEASED = "## [0.1.0] - 2026-01-02\n\n### Added\n- Old (#1)\n\n### Removed\n- Older (#2)\n"
README = "# Changelog fragments\n"


def run_main(root: pathlib.Path, *argv: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = changelog.main(argv, root)
    return code, out.getvalue(), err.getvalue()


class ParseTests(unittest.TestCase):
    def entries(self, text: str) -> dict[str, tuple[str, ...]]:
        fragment = changelog.parse("a.md", text)
        self.assertEqual(fragment.name, "a.md")
        return dict(fragment.entries)

    def rejected(self, text: str, message: str, name: str = "a.md") -> None:
        with self.assertRaises(changelog.FragmentError) as caught:
            changelog.parse(name, text)
        self.assertEqual(str(caught.exception), message)

    def test_every_heading_with_its_bullets(self) -> None:
        text = (
            "### Fixed\n- F (#4)\n\n### Added\n- A (#1)\n- B (#2)\n\n### Removed\n- R (#3)\n\n### Changed\n- C (#5)\n"
        )
        self.assertEqual(
            self.entries(text),
            {
                "Fixed": ("- F (#4)",),
                "Added": ("- A (#1)", "- B (#2)"),
                "Removed": ("- R (#3)",),
                "Changed": ("- C (#5)",),
            },
        )

    def test_continuation_lines_stay_with_their_bullet_and_blank_lines_go(self) -> None:
        text = "\n### Added\n\n- A\n  more (#1)\n\n    - sub\n- B (#2)  \n  end\n\n"
        self.assertEqual(self.entries(text), {"Added": ("- A", "  more (#1)", "    - sub", "- B (#2)", "  end")})

    def test_windows_line_ends_are_accepted(self) -> None:
        self.assertEqual(self.entries("### Added\r\n- A (#1)\r\n"), {"Added": ("- A (#1)",)})

    def test_a_skip_fragment_has_no_entries(self) -> None:
        self.assertEqual(self.entries("skip: tests only\n"), {})
        self.assertEqual(self.entries("\nskip: x\n\n"), {})

    def test_a_skip_without_a_reason(self) -> None:
        for text in ("skip:\n", "skip:   \n"):
            with self.subTest(text=text):
                self.rejected(text, "a skip fragment is the single line `skip: <reason>`")

    def test_a_skip_next_to_something_else(self) -> None:
        for text in ("skip: a\n### Added\n- A (#1)\n", "### Added\nskip: a\n", "skip: a\nskip: b\n"):
            with self.subTest(text=text):
                self.rejected(text, "a skip fragment is the single line `skip: <reason>`")

    def test_an_empty_fragment(self) -> None:
        for text in ("", "\n  \n\t\n"):
            with self.subTest(text=text):
                self.rejected(text, "empty; write an entry or `skip: <reason>`")

    def test_file_names(self) -> None:
        for name in ("feat-x.md", "7.md", "Fix_a.b-c.md"):
            with self.subTest(name=name):
                self.assertEqual(changelog.parse(name, "skip: x").name, name)
        for name in ("feat x.md", "-x.md", ".x.md", ".md", "x.txt", "x.md.bak", "x.md\n", "xmd", "\u00e4.md"):
            with self.subTest(name=name):
                self.rejected(
                    "skip: x",
                    "a file name has only letters, digits, `.`, `_` and `-`, and ends in .md",
                    name,
                )

    def test_an_unknown_heading(self) -> None:
        for line in ("### Security", "## Added", "### added", "#### Added", "###Added"):
            with self.subTest(line=line):
                self.rejected(f"### Added\n- A (#1)\n{line}\n- B (#2)\n", f"line 3: '{line}' is not one of {TITLES}")

    def test_a_heading_twice(self) -> None:
        self.rejected("### Added\n- A (#1)\n\n### Added\n- B (#2)\n", "line 4: `### Added` appears twice")
        self.rejected("### Added\n### Added\n- B (#2)\n", "line 2: `### Added` appears twice")

    def test_text_before_the_first_heading(self) -> None:
        self.rejected("\n- A (#1)\n", f"line 2: expected a heading ({TITLES}) before '- A (#1)'")

    def test_a_line_that_is_neither_a_bullet_nor_indented(self) -> None:
        message = "expected a bullet `- ...` or a line indented by two spaces, got"
        for line in ("text", "* star", "-x", " one space", "\ttab", "-", "\u00e4"):
            with self.subTest(line=line):
                self.rejected(f"### Added\n- A (#1)\n{line}\n", f"line 3: {message} {line!a}")

    def test_an_indented_line_without_a_bullet(self) -> None:
        self.rejected(
            "### Added\n- A (#1)\n### Fixed\n  text (#1)\n",
            "line 4: expected a bullet `- ...` or a line indented by two spaces, got '  text (#1)'",
        )

    def test_a_heading_without_a_bullet(self) -> None:
        self.rejected("### Added\n- A (#1)\n### Fixed\n", "`### Fixed` has no bullet")
        self.rejected("### Added\n### Fixed\n- A (#1)\n", "`### Added` has no bullet")

    def test_a_bullet_without_a_reference(self) -> None:
        self.rejected(
            "### Added\n- A (#1)\n- B\n  more\n- C (#2)\n",
            "line 3: the bullet names no issue or pull request (`#123`)",
        )

    def test_what_counts_as_a_reference(self) -> None:
        for text in ("(#1)", "#20,", "[#3](https://example.com/3)", "(T-1, #45)"):
            with self.subTest(text=text):
                self.assertEqual(self.entries(f"### Added\n- {text}\n"), {"Added": (f"- {text}",)})
        for text in ("other#1", "a/#1", "&#64;", "#0", "#abc", "#12ab", "1"):
            with self.subTest(text=text):
                self.rejected(
                    f"### Added\n- {text}\n", "line 2: the bullet names no issue or pull request (`#123`)"
                )


class TreeTests(unittest.TestCase):
    """A directory with a CHANGELOG.md and fragments, no git."""

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = pathlib.Path(directory.name)
        self.write("changelog.d/README.md", README)

    def write(self, name: str, text: str) -> None:
        path = self.root / name
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(text.encode())

    def read(self, name: str) -> str:
        return (self.root / name).read_bytes().decode()

    def left(self) -> list[str]:
        return sorted(path.name for path in (self.root / "changelog.d").iterdir())


class CheckFragmentsTests(TreeTests):
    def test_only_the_readme(self) -> None:
        self.assertEqual(run_main(self.root, "check"), (0, "OK: 0 changelog fragment(s).\n", ""))

    def test_valid_fragments(self) -> None:
        self.write("changelog.d/a.md", "### Added\n- \u00e4 (#1)\n")
        self.write("changelog.d/b.md", "skip: x\n")
        self.assertEqual(run_main(self.root, "check"), (0, "OK: 2 changelog fragment(s).\n", ""))

    def test_every_broken_fragment_is_named(self) -> None:
        self.write("changelog.d/a.md", "")
        (self.root / "changelog.d/b.md").write_bytes(b"\xff")
        (self.root / "changelog.d/c.md").mkdir()
        self.write("changelog.d/d.md", "skip: x\n")
        self.write("changelog.d/e.txt", "skip: x\n")
        self.assertEqual(
            run_main(self.root, "check"),
            (
                1,
                "::error::changelog.d/'a.md': empty; write an entry or `skip: <reason>`\n"
                "::error::changelog.d/'b.md': not UTF-8\n"
                "::error::changelog.d/'c.md': not a file\n"
                "::error::changelog.d/'e.txt': a file name has only letters, digits, `.`, `_` and `-`, "
                "and ends in .md\n",
                "",
            ),
        )


class CollectTests(TreeTests):
    def collected(self, unreleased: str, released: str = RELEASED) -> str:
        """The new `[Unreleased]` section; the text around it must be untouched."""
        before = HEAD + "## [Unreleased]\n"
        self.write("CHANGELOG.md", before + unreleased + released)
        code, _, err = run_main(self.root, "collect")
        self.assertEqual((code, err), (0, ""))
        after = self.read("CHANGELOG.md")
        self.assertEqual(after[: len(before)], before)
        self.assertEqual(after[len(after) - len(released) :], released)
        return after[len(before) : len(after) - len(released)]

    def test_entries_go_first_under_their_headings_in_file_name_order(self) -> None:
        self.write("changelog.d/b.md", "### Fixed\n- B fix (#2)\n### Added\n- B (#2)\n")
        self.write("changelog.d/a.md", "### Added\n- A \u00e4\n  more (#1)\n- A2 (#1)\n")
        self.write("changelog.d/c.md", "skip: x\n")
        self.assertEqual(
            self.collected("\n### Added\n- Old (#9)\n\n### Fixed\n- Old fix (#9)\n\n"),
            "\n### Added\n- A \u00e4\n  more (#1)\n- A2 (#1)\n- B (#2)\n- Old (#9)\n\n"
            "### Fixed\n- B fix (#2)\n- Old fix (#9)\n\n",
        )
        self.assertEqual(self.left(), ["README.md"])

    def test_a_heading_that_is_there_twice_takes_them_at_the_first(self) -> None:
        self.write("changelog.d/a.md", "### Changed\n- A (#1)\n")
        self.assertEqual(
            self.collected("\n### Changed\n- X (#8)\n\n### Fixed\n- Y (#8)\n\n### Changed\n- Z (#9)\n\n"),
            "\n### Changed\n- A (#1)\n- X (#8)\n\n### Fixed\n- Y (#8)\n\n### Changed\n- Z (#9)\n\n",
        )

    def test_missing_headings_are_created_in_order(self) -> None:
        self.write("changelog.d/a.md", "### Fixed\n- F (#1)\n### Removed\n- R (#1)\n### Added\n- A (#1)\n")
        self.assertEqual(
            self.collected("\n### Changed\n- X (#9)\n\n"),
            "\n### Added\n- A (#1)\n\n### Changed\n- X (#9)\n\n### Removed\n- R (#1)\n\n### Fixed\n- F (#1)\n\n",
        )

    def test_a_missing_heading_goes_before_the_first_later_one(self) -> None:
        self.write("changelog.d/a.md", "### Changed\n- C (#1)\n")
        self.assertEqual(
            self.collected("\n### Added\n- X (#9)\n\n### Removed\n- Y (#9)\n\n### Fixed\n- Z (#9)\n\n"),
            "\n### Added\n- X (#9)\n\n### Changed\n- C (#1)\n\n### Removed\n- Y (#9)\n\n### Fixed\n- Z (#9)\n\n",
        )

    def test_an_empty_section_after_a_release(self) -> None:
        self.write("changelog.d/a.md", "### Fixed\n- F (#1)\n### Added\n- A (#1)\n")
        self.assertEqual(self.collected("\n"), "\n### Added\n- A (#1)\n\n### Fixed\n- F (#1)\n\n")

    def test_a_file_without_a_release(self) -> None:
        self.write("changelog.d/a.md", "### Fixed\n- F (#1)\n")
        self.assertEqual(
            self.collected("\n### Added\n- X (#9)\n", ""), "\n### Added\n- X (#9)\n\n### Fixed\n- F (#1)\n"
        )

    def test_without_an_entry_the_changelog_stays_as_it_is(self) -> None:
        self.write("changelog.d/a.md", "skip: x\n")
        self.assertEqual(self.collected("\n### Added\n- X (#9)\n\n"), "\n### Added\n- X (#9)\n\n")
        self.assertEqual(self.left(), ["README.md"])

    def test_the_report(self) -> None:
        self.write("CHANGELOG.md", HEAD + "## [Unreleased]\n")
        self.write("changelog.d/a.md", "### Added\n- A (#1)\n")
        self.write("changelog.d/b.md", "skip: x\n")
        self.assertEqual(
            run_main(self.root, "collect"), (0, "Collected 2 changelog fragment(s) into CHANGELOG.md.\n", "")
        )

    def test_a_dry_run_prints_the_section_and_changes_nothing(self) -> None:
        before = HEAD + "## [Unreleased]\n\n### Added\n- X (#9)\n\n" + RELEASED
        self.write("CHANGELOG.md", before)
        self.write("changelog.d/a.md", "### Added\n- A (#1)\n")
        self.assertEqual(
            run_main(self.root, "collect", "--dry-run"),
            (0, "## [Unreleased]\n\n### Added\n- A (#1)\n- X (#9)\n\n", ""),
        )
        self.assertEqual(self.read("CHANGELOG.md"), before)
        self.assertEqual(self.left(), ["README.md", "a.md"])

    def test_nothing_is_written_while_a_fragment_is_broken(self) -> None:
        before = HEAD + "## [Unreleased]\n\n" + RELEASED
        self.write("CHANGELOG.md", before)
        self.write("changelog.d/a.md", "### Added\n- A (#1)\n")
        self.write("changelog.d/b.md", "")
        self.assertEqual(
            run_main(self.root, "collect"),
            (1, "::error::changelog.d/'b.md': empty; write an entry or `skip: <reason>`\n", ""),
        )
        self.assertEqual(self.read("CHANGELOG.md"), before)
        self.assertEqual(self.left(), ["README.md", "a.md", "b.md"])

    def test_nothing_is_deleted_without_exactly_one_unreleased_heading(self) -> None:
        self.write("changelog.d/a.md", "### Added\n- A (#1)\n")
        for text in (HEAD + RELEASED, HEAD + "## [Unreleased]\n\n## [Unreleased]\n"):
            with self.subTest(text=text):
                self.write("CHANGELOG.md", text)
                self.assertEqual(
                    run_main(self.root, "collect"),
                    (2, "", "error: CHANGELOG.md needs exactly one line `## [Unreleased]`\n"),
                )
                self.assertEqual(self.read("CHANGELOG.md"), text)
                self.assertEqual(self.left(), ["README.md", "a.md"])


NO_FRAGMENT = (
    "::error::no changelog fragment: add changelog.d/feat-x.md with an entry or `skip: <reason>` "
    "(changelog.d/README.md)\n"
)
DIRECT_EDIT = (
    "::error::CHANGELOG.md is edited directly: move the entry to changelog.d/feat-x.md (changelog.d/README.md)\n"
)


class PullRequestTests(TreeTests):
    """The rules of a pull request, on a repository with a branch `feat/x` off `main`."""

    def setUp(self) -> None:
        super().setUp()
        self.git("init", "-q", "-b", "main")
        for key, value in (
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ):
            self.git("config", key, value)
        self.write("CHANGELOG.md", HEAD + "## [Unreleased]\n\n" + RELEASED)
        self.write("changelog.d/merged.md", "### Added\n- Merged (#1)\n")
        self.commit()
        self.git("checkout", "-q", "-b", "feat/x")

    def git(self, *args: str) -> None:
        subprocess.run(["git", *args], cwd=self.root, check=True, capture_output=True)

    def commit(self) -> None:
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "change")

    def check(self, *argv: str) -> tuple[int, str, str]:
        return run_main(self.root, "check", "--base", "main", *argv)

    def test_a_new_fragment_is_enough(self) -> None:
        self.write("changelog.d/feat-x.md", "### Added\n- X (#2)\n")
        self.commit()
        self.assertEqual(self.check(), (0, "OK: 2 changelog fragment(s).\n", ""))

    def test_a_changed_fragment_is_enough(self) -> None:
        self.write("changelog.d/merged.md", "### Added\n- Merged, corrected (#1)\n")
        self.commit()
        self.assertEqual(self.check(), (0, "OK: 1 changelog fragment(s).\n", ""))

    def test_no_fragment(self) -> None:
        self.write("code.txt", "x\n")
        self.commit()
        self.assertEqual(self.check(), (1, NO_FRAGMENT, ""))

    def test_the_readme_and_a_deleted_fragment_do_not_count(self) -> None:
        self.write("changelog.d/README.md", "# Other\n")
        (self.root / "changelog.d/merged.md").unlink()
        self.commit()
        self.assertEqual(self.check(), (1, NO_FRAGMENT, ""))

    def test_a_direct_edit(self) -> None:
        self.write("CHANGELOG.md", HEAD + "## [Unreleased]\n\n### Added\n- X (#2)\n\n" + RELEASED)
        self.commit()
        self.assertEqual(self.check(), (1, DIRECT_EDIT + NO_FRAGMENT, ""))
        self.write("changelog.d/feat-x.md", "### Added\n- X (#2)\n")
        self.commit()
        self.assertEqual(self.check(), (1, DIRECT_EDIT, ""))

    def test_a_rename_of_the_changelog_is_an_edit(self) -> None:
        self.git("mv", "CHANGELOG.md", "HISTORY.md")
        self.write("changelog.d/feat-x.md", "skip: x\n")
        self.commit()
        self.assertEqual(self.check(), (1, DIRECT_EDIT, ""))

    def test_a_changelog_elsewhere_is_not_the_changelog(self) -> None:
        self.write("docs/CHANGELOG.md", "x\n")
        self.write("changelog.d/feat-x.md", "skip: x\n")
        self.commit()
        self.assertEqual(self.check(), (0, "OK: 2 changelog fragment(s).\n", ""))

    def test_a_broken_fragment_is_reported_with_the_rules(self) -> None:
        self.write("changelog.d/merged.md", "")
        self.write("CHANGELOG.md", HEAD)
        self.commit()
        broken = "::error::changelog.d/'merged.md': empty; write an entry or `skip: <reason>`\n"
        self.assertEqual(self.check(), (1, broken + DIRECT_EDIT, ""))

    def test_what_main_got_meanwhile_is_not_the_branch(self) -> None:
        self.write("changelog.d/feat-x.md", "skip: x\n")
        self.commit()
        self.git("checkout", "-q", "main")
        self.write("CHANGELOG.md", HEAD + "## [Unreleased]\n")
        self.commit()
        self.git("checkout", "-q", "feat/x")
        self.assertEqual(self.check(), (0, "OK: 2 changelog fragment(s).\n", ""))

    def test_the_first_parent_of_a_merge_commit_is_the_base_in_ci(self) -> None:
        self.write("code.txt", "x\n")
        self.commit()
        self.git("checkout", "-q", "main")
        self.write("changelog.d/other.md", "skip: x\n")
        self.commit()
        self.git("merge", "-q", "--no-edit", "feat/x")
        self.git("checkout", "-q", "--detach")
        result = run_main(self.root, "check", "--base", "HEAD^1", "--branch", "feat/x")
        self.assertEqual(result, (1, NO_FRAGMENT, ""))

    def test_exempt_branches(self) -> None:
        self.write("CHANGELOG.md", HEAD)
        self.commit()
        for branch in ("dependabot/npm_and_yarn/web/x-1", "chore/changelog-typo", "chore/release-0.2.0"):
            with self.subTest(branch=branch):
                self.assertEqual(self.check("--branch", branch), (0, "OK: 1 changelog fragment(s).\n", ""))
        for branch in ("dependabot", "chore/changelog", "chore/release", "feat/chore/release-1"):
            with self.subTest(branch=branch):
                self.assertEqual(self.check("--branch", branch)[0], 1)

    def test_an_exempt_branch_still_needs_fragments_that_parse(self) -> None:
        self.write("changelog.d/merged.md", "")
        self.assertEqual(
            self.check("--branch", "chore/release-1"),
            (1, "::error::changelog.d/'merged.md': empty; write an entry or `skip: <reason>`\n", ""),
        )

    def test_an_unknown_base_fails_the_check(self) -> None:
        with mock.patch.dict(os.environ, {"LC_ALL": "C"}):
            code, out, err = run_main(self.root, "check", "--base", "missing")
        self.assertEqual((code, out), (2, ""))
        self.assertRegex(err, r"\Aerror: git diff failed: fatal: .*missing\.\.\.HEAD")


class ArgumentTests(unittest.TestCase):
    def exit_of(self, *argv: str) -> tuple[object, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with (
            mock.patch.dict(os.environ, {"COLUMNS": "300"}),
            contextlib.redirect_stdout(out),
            contextlib.redirect_stderr(err),
            self.assertRaises(SystemExit) as caught,
        ):
            changelog.main(argv)
        return caught.exception.code, out.getvalue(), err.getvalue()

    def test_a_command_is_required(self) -> None:
        code, out, err = self.exit_of()
        self.assertEqual((code, out), (2, ""))
        self.assertIn("required: command", err)

    def test_the_help_texts(self) -> None:
        for argv, texts in (
            ((), (changelog.CHECK_HELP, changelog.COLLECT_HELP)),
            (("check",), (changelog.BASE_HELP, changelog.BRANCH_HELP)),
            (("collect",), (changelog.DRY_RUN_HELP,)),
        ):
            code, out, err = self.exit_of(*argv, "--help")
            self.assertEqual((code, err), (0, ""))
            for text in texts:
                with self.subTest(text=text):
                    self.assertIn(text, out)


if __name__ == "__main__":
    unittest.main()
