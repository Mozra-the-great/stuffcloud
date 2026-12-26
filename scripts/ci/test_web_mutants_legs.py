#!/usr/bin/env python3
"""The legs of the job `web-mutants` are the whole changed scope of both packages (#381).

A leg that is missing leaves the mutants of its files out and stays green. That the shares of
web/stryker.shared.mjs are a split is tested in web/tests/stryker-scope.test.ts. The workflow is read as text
(the standard library has no YAML).

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import pathlib
import re
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

from test_deep_tests import jobs  # noqa: E402

REPO = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW = REPO / ".github" / "workflows" / "ci.yml"
NIGHTLY = REPO / ".github" / "workflows" / "deep-tests.yml"
SHARED = REPO / "web" / "stryker.shared.mjs"
PACKAGES = sorted(path.parent.relative_to(REPO / "web").as_posix()
                  for path in (REPO / "web").glob("*/*/stryker.config.mjs"))

LEG = re.compile(r"^          - \{ package: ([\w/-]+), shard: '(\d+)/(\d+)', report: ([\w-]+) \}$", re.MULTILINE)

GATE = '''      - name: Gate
        if: ${{{{ !cancelled(){condition} }}}}
        working-directory: .
        env:
          PACKAGE: ${{{{ matrix.package }}}}
        run: python3 scripts/ci/web_mutation_gate.py {option}"web/$PACKAGE/reports/mutation/mutation.json"
'''


def web_mutants_job(workflow: str) -> str:
    """The text of the job `web-mutants`, without its comments."""
    match = re.search(r"^  web-mutants:\n(.*?)(?=^  [\w-]+:|\Z)", workflow, flags=re.MULTILINE | re.DOTALL)
    if match is None:
        raise ValueError("the workflow has no job `web-mutants`")
    return re.sub(r"^ *#.*\n", "", match[1], flags=re.MULTILINE)


def problems(legs: list[tuple[str, str, str, str]]) -> list[str]:
    """What keeps the legs from being one whole split of every package."""
    result = []
    if len({report for *_leg, report in legs}) != len(legs):
        result.append("two legs have the same report artifact")
    for package in sorted({leg[0] for leg in legs} | set(PACKAGES)):
        shards = sorted((int(index), int(count)) for of, index, count, _report in legs if of == package)
        if not shards or shards != [(index, len(shards)) for index in range(len(shards))]:
            result.append(f"{package}: the shards {shards} are not all shares of one split")
    return result


class WebMutantsLegs(unittest.TestCase):
    def setUp(self) -> None:
        self.workflow = WORKFLOW.read_text(encoding="utf-8")
        self.job = web_mutants_job(self.workflow)

    def test_the_legs_are_the_whole_split_of_every_package(self) -> None:
        self.assertEqual(PACKAGES, ["apps/web", "packages/tools"])
        self.assertEqual(problems(LEG.findall(self.job)), [])
        matrix = re.search(r"^      matrix:\n(.*?)(?=^    \w)", self.job, flags=re.MULTILINE | re.DOTALL)
        assert matrix is not None
        first, *entries = matrix[1].splitlines()
        self.assertEqual(first, "        include:")
        self.assertEqual(len(entries), len(LEG.findall(self.job)))

    def test_a_split_with_a_hole_is_found(self) -> None:
        whole = [("packages/tools", "0", "1", "t"), ("apps/web", "0", "2", "a"), ("apps/web", "1", "2", "b")]
        self.assertEqual(problems(whole), [])
        for broken in (
            [],
            whole[1:],
            whole[:2],
            [*whole, ("apps/web", "1", "2", "c")],
            [*whole[:2], ("apps/web", "1", "3", "b")],
            [*whole[:2], ("apps/web", "1", "2", "a")],
            [*whole, ("apps/api", "1", "2", "c")],
        ):
            with self.subTest(broken=broken):
                self.assertNotEqual(problems(broken), [])

    def test_the_count_and_the_run_use_the_same_list_and_share(self) -> None:
        both = ("          STRYKER_CHANGED_FILES_FILE: ${{ runner.temp }}/changed.txt\n"
                "          STRYKER_SHARD: ${{ matrix.shard }}\n")
        self.assertEqual(self.job.count(both), 2)
        self.assertEqual(self.job.count("STRYKER_"), 4)
        self.assertEqual(re.findall(r"^.*stryker run.*$", self.job, flags=re.MULTILINE),
                         ["        run: pnpm exec stryker run"])
        self.assertIn("name: stryker-report-${{ matrix.report }}\n", self.job)

    def test_only_a_leg_without_a_file_does_not_start_stryker(self) -> None:
        conditions = re.findall(r"^ +(?:- )?if: (.*)$", self.job, flags=re.MULTILINE)
        self.assertEqual(conditions, ["${{ steps.scope.outputs.files != '0' }}",
                                      "${{ !cancelled() && steps.scope.outputs.files != '0' }}",
                                      "${{ always() && steps.scope.outputs.files != '0' }}"])
        self.assertNotIn("continue-on-error", self.job)
        needs = re.search(r"^  build:\n(?:    .*\n)*?    needs: \[(.+)\]$", self.workflow, flags=re.MULTILINE)
        assert needs is not None
        self.assertIn("web-mutants", needs[1].split(", "))

    def test_the_gate_reads_the_report_after_the_run(self) -> None:
        self.assertEqual(self.job.count(GATE.format(condition=" && steps.scope.outputs.files != '0'", option="--allow-empty ")), 1)
        self.assertEqual(self.job.count("web_mutation_gate.py"), 1)
        self.assertLess(self.job.index("stryker run"), self.job.index("web_mutation_gate.py"))
        # Without its option the report may not be empty: every leg of the nightly run has files with mutants.
        nightly = jobs(NIGHTLY.read_text(encoding="utf-8"))["web-mutants-full"]
        self.assertEqual(nightly.count(GATE.format(condition="", option="")), 1)
        self.assertEqual(nightly.count("web_mutation_gate.py"), 1)
        self.assertLess(nightly.index("stryker run"), nightly.index("web_mutation_gate.py"))
        self.assertNotIn("continue-on-error", nightly)
        # The file that Stryker writes.
        self.assertIn("jsonReporter: { fileName: 'reports/mutation/mutation.json' }", SHARED.read_text(encoding="utf-8"))

    def test_no_earlier_report_decides_about_a_mutant(self) -> None:
        # Stryker takes over "killed" when the mutated line and the text of its test did not change, and does
        # not see a changed helper: only a run that reads no report finds every survivor (ADR 0007).
        for text in (self.job, SHARED.read_text(encoding="utf-8")):
            self.assertNotIn("incremental", text.lower())
        self.assertNotIn("reports/mutation\n", self.job)
        self.assertEqual(re.findall(r"^          path: (.+)$", self.job, flags=re.MULTILINE),
                         ["${{ steps.pnpm-store.outputs.path }}", "|"])

    def test_a_workflow_without_the_job_is_an_error(self) -> None:
        with self.assertRaises(ValueError):
            web_mutants_job("jobs:\n  build:\n")


if __name__ == "__main__":
    unittest.main()
