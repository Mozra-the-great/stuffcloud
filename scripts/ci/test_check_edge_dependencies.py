#!/usr/bin/env python3
"""Tests of the gate on what is in `edge` (check_edge_dependencies.py)."""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_edge_dependencies as ced  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
WORKSPACE = """
[workspace.dependencies]
stuffcloud-core = { path = "crates/core" }
stuffcloud-app = { path = "crates/app" }
innocent = { package = "stuffcloud-db", path = "crates/db" }
hyper = "1"
"""
EDGE = '[dependencies]\nhyper.workspace = true\nstuffcloud-core.workspace = true\ntokio = "1"\n'


class CheckTest(unittest.TestCase):
    def findings(self, crates: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "Cargo.toml").write_text(WORKSPACE, encoding="utf-8")
            for name, text in crates.items():
                folder = root / "crates" / name
                folder.mkdir(parents=True)
                (folder / "Cargo.toml").write_text(f'[package]\nname = "stuffcloud-{name}"\n{text}', encoding="utf-8")
            return ced.check(root)

    def edge(self, more: str, **others: str) -> list[str]:
        return self.findings({"edge": EDGE + more, "core": "", "app": "", "db": "", **others})

    def test_reviewed_dependencies_pass(self) -> None:
        self.assertEqual(self.edge(""), [])

    def test_a_crate_with_accounts_fails_however_it_is_named(self) -> None:
        for more, name in (
            ("stuffcloud-app.workspace = true\n", "app"),
            ('stuffcloud-app = { path = "../app" }\n', "app"),
            ("innocent.workspace = true\n", "db"),
            ('small = { package = "stuffcloud-db", path = "../db" }\n', "db"),
            ("[build-dependencies]\nstuffcloud-app.workspace = true\n", "app"),
            ("[target.'cfg(unix)'.dependencies]\nstuffcloud-app.workspace = true\n", "app"),
        ):
            with self.subTest(more=more):
                expected = [f"stuffcloud-edge depends on stuffcloud-{name}, which must not be in edge"]
                self.assertEqual(self.edge(more), expected)

    def test_a_crate_behind_another_one_fails(self) -> None:
        core = "[dependencies]\ninnocent.workspace = true\nanything = \"1\"\n"
        findings = self.findings({"edge": EDGE, "core": core, "db": ""})
        self.assertEqual(findings, ["stuffcloud-core depends on stuffcloud-db, which must not be in edge"])

    def test_crates_that_need_each_other_come_to_an_end(self) -> None:
        core = "[dependencies]\nstuffcloud-edge-db = { path = \"../edge-db\" }\n"
        edge_db = "[dependencies]\nstuffcloud-core.workspace = true\nserde = \"1\"\n"
        findings = self.findings({"edge": EDGE, "core": core, "edge-db": edge_db})
        self.assertEqual(findings, ["stuffcloud-edge-db depends on serde, which is not reviewed for edge"])

    def test_a_dependency_that_nobody_reviewed_fails(self) -> None:
        more = 'reqwest = "1"\naxum = { version = "1" }\n'
        expected = [f"stuffcloud-edge depends on {name}, which is not reviewed for edge" for name in ("axum", "reqwest")]
        self.assertEqual(self.edge(more), expected)

    def test_what_only_tests_need_does_not_count(self) -> None:
        self.assertEqual(self.edge('[dev-dependencies]\ntempfile = "1"\nstuffcloud-app.workspace = true\n'), [])

    def test_a_table_for_one_platform_hides_no_other(self) -> None:
        more = "reqwest = \"1\"\n[target.'cfg(unix)'.dependencies]\naxum = \"1\"\n[target.'cfg(windows)'.dependencies]\nhyper = \"1\"\n"
        expected = [f"stuffcloud-edge depends on {name}, which is not reviewed for edge" for name in ("axum", "reqwest")]
        self.assertEqual(self.edge(more), expected)

    def test_without_the_crate_there_is_nothing_to_trust(self) -> None:
        self.assertEqual(self.findings({"core": ""}), ["there is no crate stuffcloud-edge"])


class MainTest(unittest.TestCase):
    def run_main(self, *arguments: str) -> tuple[int, str]:
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = ced.main(["check_edge_dependencies.py", *arguments])
        return code, output.getvalue()

    def test_the_repository_is_clean(self) -> None:
        self.assertEqual(ced.check(REPO), [])
        self.assertEqual(self.run_main(), (0, ""))
        self.assertEqual(self.run_main(str(REPO)), (0, ""))

    def test_without_an_argument_it_is_the_repository_of_the_script(self) -> None:
        with mock.patch.object(ced, "check", return_value=[]) as check:
            self.assertEqual(self.run_main(), (0, ""))
        check.assert_called_once_with(REPO)

    def test_a_finding_fails(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            (Path(directory) / "Cargo.toml").write_text(WORKSPACE, encoding="utf-8")
            self.assertEqual(self.run_main(directory), (1, "there is no crate stuffcloud-edge\n"))

    def test_nothing_forbidden_was_reviewed(self) -> None:
        self.assertEqual(ced.OURS, {"stuffcloud-edge", "stuffcloud-edge-db", "stuffcloud-core"})


if __name__ == "__main__":
    unittest.main()
