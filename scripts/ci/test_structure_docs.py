#!/usr/bin/env python3
"""The overview docs/structure/README.md is complete: every file of its folder, every crate, every folder of the web app.

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import pathlib
import re
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
FOLDER = REPO / "docs" / "structure"

LINK = re.compile(r"\]\(([^)]+)\)")
ENTRY = re.compile(r"^- `([^`]+)`: ", re.MULTILINE)


class StructureDocs(unittest.TestCase):
    def setUp(self) -> None:
        self.overview = (FOLDER / "README.md").read_text(encoding="utf-8")
        self.entries = ENTRY.findall(self.overview)

    def test_the_overview_links_every_file_of_the_folder_and_nothing_else(self) -> None:
        files = {path.name for path in FOLDER.iterdir()} - {"README.md"}
        self.assertEqual(set(LINK.findall(self.overview)), files)

    def test_every_crate_has_an_entry_and_no_entry_is_left_over(self) -> None:
        crates = sorted(f"crates/{path.parent.name}" for path in REPO.glob("crates/*/Cargo.toml"))
        self.assertIn("crates/core", crates)
        self.assertEqual([entry for entry in self.entries if entry.startswith("crates/")], crates)

    def test_every_folder_of_the_web_app_has_an_entry_and_no_entry_is_left_over(self) -> None:
        folders = sorted(f"src/{path.name}" for path in (REPO / "web/apps/web/src").iterdir() if path.is_dir())
        self.assertIn("src/app", folders)
        self.assertEqual([entry for entry in self.entries if entry.startswith("src/")], folders)


if __name__ == "__main__":
    unittest.main()
