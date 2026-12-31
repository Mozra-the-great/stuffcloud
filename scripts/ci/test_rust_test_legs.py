#!/usr/bin/env python3
"""The legs of the job `test` run every test of every crate in both profiles (#381).

The job in .github/workflows/ci.yml splits the workspace, and the tests of the store by name. A part that is
missing, an excluded crate that no other part runs, or two halves of the store that do not name the same tests
leave tests out and stay green. The workflow is read as text (the standard library
has no YAML).

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import pathlib
import re
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW = REPO / ".github" / "workflows" / "ci.yml"
STORE = REPO / "crates" / "db" / "src" / "lib.rs"
SPLIT = "stuffcloud-db"
APP = REPO / "crates" / "app"


def rust_test_job(workflow: str) -> str:
    """The text of the job `test`, without its comments."""
    match = re.search(r"^  test:\n(.*?)(?=^  [\w-]+:|\Z)", workflow, flags=re.MULTILINE | re.DOTALL)
    if match is None:
        raise ValueError("the workflow has no job `test`")
    return re.sub(r"^ *#.*\n", "", match[1], flags=re.MULTILINE)


class RustTestLegs(unittest.TestCase):
    def setUp(self) -> None:
        self.workflow = WORKFLOW.read_text(encoding="utf-8")
        self.job = rust_test_job(self.workflow)

    def test_every_part_runs_in_both_profiles(self) -> None:
        self.assertRegex(self.job, r"(?m)^        profile: \[debug, release\]\n        part: \[db-1, db-2, app-1, app-2, others\]$")
        for word in ("exclude:", "include:", "continue-on-error"):
            self.assertNotIn(word, self.job)

    def test_the_parts_together_are_the_workspace(self) -> None:
        parts = re.findall(r"^ +([\w-]+)\) scope=\((.*?)\); names=\((.*?)\) ;;$", self.job, flags=re.MULTILINE)
        # What `db-1` names is what `db-2` skips: the same list, so every test is in exactly one of them.
        self.assertEqual(
            parts,
            [
                ("db-1", f"--package {SPLIT} --all-targets", '"${first[@]}"'),
                ("db-2", f"--package {SPLIT} --all-targets", '"${first[@]/#/--skip=}"'),
                ("app-1", "--package stuffcloud-app --lib --bins", ""),
                ("app-2", "--package stuffcloud-app --test '*'", ""),
                ("others", f"--workspace --exclude {SPLIT} --exclude stuffcloud-app --all-targets", ""),
            ],
        )
        self.assertEqual(self.job.count("first"), 3)
        self.assertIn('          read -ra first <<< "$DB_FIRST"\n', self.job)
        self.assertEqual(self.job.count("--exclude"), 2)

    def test_the_two_parts_of_the_app_are_all_its_targets(self) -> None:
        # `--all-targets` is also the examples and the benches, which neither part names: `app` has none.
        self.assertTrue((APP / "tests").is_dir())
        for folder in ("examples", "benches"):
            self.assertFalse((APP / folder).exists(), folder)
        self.assertNotRegex((APP / "Cargo.toml").read_text(encoding="utf-8"), r"(?m)^\[\[(example|bench)\]\]")

    def test_the_first_half_of_the_store_names_modules(self) -> None:
        # A name that no test has would leave `db-1` empty and put everything into `db-2`: complete, but too long.
        self.assertEqual(self.job.count("DB_FIRST:"), 1)
        names = re.search(r"^          DB_FIRST: '([a-z_: ]+)'$", self.job, flags=re.MULTILINE)
        assert names is not None
        modules = re.findall(r"^pub mod (\w+);$", STORE.read_text(encoding="utf-8"), flags=re.MULTILINE)
        first = names[1].split()
        self.assertEqual(len(set(first)), len(first))
        self.assertLess(len(first), len(modules))
        for name in first:
            self.assertIn(name, [f"{module}::" for module in modules])

    def test_every_target_and_the_doc_tests_run(self) -> None:
        commands = re.findall(r"cargo test .*", self.job)
        self.assertEqual(
            commands,
            [
                'cargo test "${scope[@]}" --all-features --locked -- "${names[@]}"',
                "cargo test --package stuffcloud-storage --all-targets --all-features --locked",
                "cargo test --workspace --doc --locked",
            ],
        )
        self.assertEqual(re.findall(r"^        if: .*$", self.job, flags=re.MULTILINE),
                         ["        if: ${{ matrix.profile == 'debug' && matrix.part == 'others' }}"] * 2)

    def test_a_workflow_without_the_job_is_an_error(self) -> None:
        with self.assertRaises(ValueError):
            rust_test_job("jobs:\n  build:\n")


if __name__ == "__main__":
    unittest.main()
