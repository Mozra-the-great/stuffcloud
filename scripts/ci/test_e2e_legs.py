#!/usr/bin/env python3
"""Every end-to-end spec runs in both browsers (#381).

The job `e2e` of .github/workflows/ci.yml splits the tests into legs. A leg that is missing leaves tests
out and stays green, and so does a project of the Playwright configuration that ignores a file. The
files are read as text (the standard library has no YAML).

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import pathlib
import re
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW = REPO / ".github" / "workflows" / "ci.yml"
E2E = REPO / "web" / "apps" / "web" / "e2e"
BROWSERS = ["chromium", "firefox"]

LEG = re.compile(r"^          - \{ leg: ([\w-]+), browser: (\w+), shard: (\d+)/(\d+) \}$", re.MULTILINE)
# What leaves tests out of a run: options of the configuration and of the command line, calls in a spec.
FILTER = re.compile(r"\b(?:testIgnore|testMatch|grep|grepInvert|shard)\b")
LEFT_OUT = re.compile(r"\b(?:test|describe)\.(?:skip|fixme|only|fail)\b")


def e2e_job(workflow: str) -> str:
    """The text of the job `e2e`, without its comments."""
    match = re.search(r"^  e2e:\n(.*?)(?=^  [\w-]+:|\Z)", workflow, flags=re.MULTILINE | re.DOTALL)
    if match is None:
        raise ValueError("the workflow has no job `e2e`")
    return re.sub(r"^ *#.*\n", "", match[1], flags=re.MULTILINE)


def legs(job: str) -> list[tuple[str, str, int, int]]:
    """Name, browser, shard and number of shards of every leg."""
    return [(name, browser, int(part), int(of)) for name, browser, part, of in LEG.findall(job)]


def problems(found: list[tuple[str, str, int, int]]) -> list[str]:
    """What keeps the legs from running every test exactly once per browser."""
    result = []
    names = [name for name, *_rest in found]
    if len(set(names)) != len(names):
        result.append("two legs have the same name (and the same report artifact)")
    for browser in sorted({leg[1] for leg in found} | set(BROWSERS)):
        shards = sorted((part, of) for _name, of_browser, part, of in found if of_browser == browser)
        if browser not in BROWSERS:
            result.append(f"{browser}: unknown browser")
        elif not shards or shards != [(part, len(shards)) for part in range(1, len(shards) + 1)]:
            result.append(f"{browser}: the shards {shards} are not all parts of one split")
    return result


class E2eLegs(unittest.TestCase):
    def setUp(self) -> None:
        self.workflow = WORKFLOW.read_text(encoding="utf-8")
        self.job = e2e_job(self.workflow)

    def test_the_legs_run_every_test_in_both_browsers(self) -> None:
        self.assertEqual(problems(legs(self.job)), [])
        # Every entry of the matrix is one that `legs` reads, and nothing takes one away.
        matrix = re.search(r"^      matrix:\n(.*?)(?=^    \w)", self.job, flags=re.MULTILINE | re.DOTALL)
        assert matrix is not None
        first, *entries = matrix[1].splitlines()
        self.assertEqual(first, "        include:")
        self.assertEqual(len(entries), len(legs(self.job)))

    def test_a_split_with_a_hole_is_found(self) -> None:
        whole = [("c", "chromium", 1, 1), ("f1", "firefox", 1, 2), ("f2", "firefox", 2, 2)]
        self.assertEqual(problems(whole), [])
        for broken in (
            [],
            whole[:2],
            whole[1:],
            [*whole, ("f3", "firefox", 2, 2)],
            [*whole[:2], ("f2", "firefox", 2, 3)],
            [*whole[:2], ("f1", "firefox", 2, 2)],
            [*whole, ("w", "webkit", 1, 1)],
        ):
            with self.subTest(broken=broken):
                self.assertNotEqual(problems(broken), [])

    def test_the_legs_reach_playwright(self) -> None:
        commands = [line.strip() for line in self.job.splitlines() if "@stuffcloud/web e2e " in line]
        self.assertEqual(
            commands,
            ['run: pnpm --filter @stuffcloud/web e2e --project="$BROWSER" --shard="$SHARD"'],
        )
        self.assertIn(
            "          BROWSER: ${{ matrix.browser }}\n          SHARD: ${{ matrix.shard }}\n"
            f"        {commands[0]}\n",
            self.job,
        )
        self.assertIn("name: playwright-report-${{ matrix.leg }}\n", self.job)

    def test_a_leg_that_fails_fails_the_build(self) -> None:
        self.assertNotIn("continue-on-error", self.job)
        self.assertNotRegex(self.job, r"(?m)^    if:")
        needs = re.search(r"^  build:\n(?:    .*\n)*?    needs: \[(.+)\]$", self.workflow, flags=re.MULTILINE)
        assert needs is not None
        self.assertIn("e2e", needs[1].split(", "))

    def test_a_failure_leaves_its_trace(self) -> None:
        # Some failures come once in hundreds of runs; the trace of that run is all there is to explain them.
        config = (E2E / "playwright.config.ts").read_text(encoding="utf-8")
        self.assertIn("    trace: 'retain-on-failure',\n", config)
        self.assertIn("outputDir: resolve(APP_ROOT, 'test-results'),", config)
        upload = self.job.split("      - name: Upload the report and the screenshots\n")[1]
        self.assertTrue(upload.startswith("        if: ${{ always() }}\n"))
        self.assertIn("            web/apps/web/test-results\n", upload)
        self.assertIn("          retention-days: 14\n", upload)

    def test_the_projects_are_the_browsers_and_take_every_spec(self) -> None:
        config = (E2E / "playwright.config.ts").read_text(encoding="utf-8")
        self.assertEqual(re.findall(r"\bname: '([^']+)'", config), BROWSERS)
        self.assertIsNone(FILTER.search(config))
        self.assertIn("testDir: resolve(import.meta.dirname, 'specs')", config)
        self.assertIn("retries: 0,", config)

    def test_playwright_finds_every_file_and_no_spec_leaves_a_test_out(self) -> None:
        files = [path for path in (E2E / "specs").rglob("*") if path.is_file()]
        self.assertTrue(files)
        for path in files:
            with self.subTest(spec=path.name):
                self.assertTrue(path.name.endswith(".spec.ts"), "Playwright runs only *.spec.ts here")
                self.assertIsNone(LEFT_OUT.search(path.read_text(encoding="utf-8")))


class ServingSuite(unittest.TestCase):
    """The hosted sites in the browsers (e2e/serving, #47): one step of the job `dev-stack`."""

    def test_it_runs_whole_in_both_browsers(self) -> None:
        workflow = WORKFLOW.read_text(encoding="utf-8")
        self.assertEqual(workflow.count("        run: pnpm --filter @stuffcloud/web e2e:serving\n"), 1)
        package = (E2E.parent / "package.json").read_text(encoding="utf-8")
        self.assertIn('"e2e:serving": "playwright test --config e2e/serving/playwright.config.ts"', package)
        config = (E2E / "serving" / "playwright.config.ts").read_text(encoding="utf-8")
        self.assertEqual(re.findall(r"\bname: '([^']+)'", config), BROWSERS)
        self.assertIsNone(FILTER.search(config))
        self.assertIn("retries: 0,", config)

    def test_no_spec_leaves_a_test_out(self) -> None:
        specs = list((E2E / "serving").glob("*.spec.ts"))
        self.assertTrue(specs)
        for path in specs:
            with self.subTest(spec=path.name):
                self.assertIsNone(LEFT_OUT.search(path.read_text(encoding="utf-8")))


if __name__ == "__main__":
    unittest.main()
