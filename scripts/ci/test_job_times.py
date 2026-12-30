#!/usr/bin/env python3
"""Unit tests for job_times.py (the warning before a job reaches its time limit, #563).

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import job_times  # noqa: E402

WORKFLOW = """name: Deep tests
on:
  schedule: x
jobs:
  one:
    runs-on: x
    timeout-minutes: 100
    steps:
      - name: a step with a limit of its own
        timeout-minutes: 7
  two-b: # why
    timeout-minutes: 5
"""


def job(name: str, seconds: int, **more: object) -> dict[str, object]:
    end = f"2026-01-02T{1 + seconds // 3600:02}:{seconds // 60 % 60:02}:{seconds % 60:02}Z"
    return {"name": name, "conclusion": "success", "started_at": "2026-01-02T01:00:00Z", "completed_at": end, **more}


def run(workflow: str, jobs: str) -> tuple[int, str, str | None]:
    """The exit code, what was printed, and the list."""
    with tempfile.TemporaryDirectory() as tmp:
        paths = [pathlib.Path(tmp) / name for name in ("workflow.yml", "jobs.jsonl", "near.md")]
        paths[0].write_text(workflow, encoding="utf-8")
        paths[1].write_text(jobs, encoding="utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = job_times.main(["job_times.py", *map(str, paths)])
        return code, out.getvalue(), paths[2].read_text(encoding="utf-8") if paths[2].exists() else None


class Limits(unittest.TestCase):
    def test_every_job_has_its_own(self) -> None:
        self.assertEqual(job_times.limits(WORKFLOW), {"one": 100, "two-b": 5})

    def test_the_jobs_begin_at_the_first_line_that_says_so(self) -> None:
        again = f"{WORKFLOW}\njobs:\n  three:\n    timeout-minutes: 9\n"
        self.assertEqual(job_times.limits(again), {"one": 100, "two-b": 5, "three": 9})

    def test_a_job_without_one_and_a_text_without_jobs_are_errors(self) -> None:
        with self.assertRaises(job_times.TimesError) as caught:
            job_times.limits("on: x\njobs:\n  one:\n    steps:\n      - timeout-minutes: 7\n")
        self.assertEqual(str(caught.exception), "the job one has no time limit")
        with self.assertRaises(job_times.TimesError) as caught:
            job_times.limits("on: x\n")
        self.assertEqual(str(caught.exception), "the workflow has no jobs")


class Near(unittest.TestCase):
    def test_more_than_eighty_percent_is_near(self) -> None:
        limit_of = {"one": 100}
        self.assertEqual(job_times.near([job("one", 80 * 60)], limit_of), [])
        self.assertEqual(job_times.near([job("one", 80 * 60 + 1)], limit_of), ["`one`: 80 of 100 minutes"])

    def test_the_one_with_the_least_room_comes_first(self) -> None:
        jobs = [job("one (0/2)", 90 * 60), job("two (a b)", 5 * 60), job("one (1/2)", 95 * 60), job("two", 60)]
        self.assertEqual(job_times.near(jobs, {"one": 100, "two": 5}), [
            "`two (a b)`: 5 of 5 minutes", "`one (1/2)`: 95 of 100 minutes", "`one (0/2)`: 90 of 100 minutes"])

    def test_a_job_that_was_cut_off_counts_and_one_that_did_not_run_does_not(self) -> None:
        for conclusion, expected in (("cancelled", 1), ("failure", 1), ("skipped", 0), (None, 0)):
            with self.subTest(conclusion=conclusion):
                found = job_times.near([job("one", 100 * 60, conclusion=conclusion)], {"one": 100})
                self.assertEqual(len(found), expected)
        self.assertIsNone(job_times.minutes({"name": "one", "started_at": "2026-01-02T01:00:00Z"}))

    def test_an_unknown_job_and_one_without_times_are_errors(self) -> None:
        with self.assertRaises(job_times.TimesError) as caught:
            job_times.near([job("three (one)", 1)], {"one": 100})
        self.assertEqual(str(caught.exception), "no job of the workflow is called three (one)")
        for broken in ({"completed_at": None}, {"started_at": "soon"}):
            with self.subTest(broken=broken), self.assertRaises(job_times.TimesError) as caught:
                job_times.near([job("one", 1, **broken)], {"one": 100})
            self.assertTrue(str(caught.exception).startswith("the job one has no times: "), caught.exception)
        with self.assertRaises(job_times.TimesError):
            job_times.minutes({"name": "one", "conclusion": "success"})


class Main(unittest.TestCase):
    def test_a_warning_and_a_line_for_each(self) -> None:
        jobs = [job("one", 99 * 60), job("two-b (x)", 290), job("one", 60)]
        self.assertEqual(run(WORKFLOW, "".join(json.dumps(each) + "\n" for each in jobs)), (
            0,
            "::warning title=Close to the time limit::`one`: 99 of 100 minutes\n"
            "::warning title=Close to the time limit::`two-b (x)`: 5 of 5 minutes\n",
            "- `one`: 99 of 100 minutes\n- `two-b (x)`: 5 of 5 minutes\n",
        ))

    def test_enough_room_is_an_empty_list(self) -> None:
        self.assertEqual(run(WORKFLOW, json.dumps(job("one", 60))),
                         (0, "OK: no job needed more than 80 % of its time limit.\n", ""))

    def test_what_cannot_be_read_fails(self) -> None:
        self.assertEqual(run(WORKFLOW, ""), (2, "::error::the run has no jobs\n", None))
        self.assertEqual(run("on: x\n", "{}"), (2, "::error::the workflow has no jobs\n", None))
        code, out, near = run(WORKFLOW, "{")
        self.assertEqual((code, out[:9], near), (2, "::error::", None))
        out_text = io.StringIO()
        with contextlib.redirect_stdout(out_text):
            self.assertEqual(job_times.main(["job_times.py", "missing.yml", "missing.jsonl", "near.md"]), 2)
        self.assertIn("missing.yml", out_text.getvalue())

    def test_the_files_are_utf8(self) -> None:
        path = pathlib.Path
        with (mock.patch.object(path, "read_text", autospec=True, side_effect=[WORKFLOW, json.dumps(job("one", 60))]) as read,
              mock.patch.object(path, "write_text", autospec=True) as write,
              contextlib.redirect_stdout(io.StringIO())):
            self.assertEqual(job_times.main(["job_times.py", "a", "b", "c"]), 0)
        self.assertEqual(read.call_args_list, [mock.call(path("a"), encoding="utf-8"), mock.call(path("b"), encoding="utf-8")])
        write.assert_called_once_with(path("c"), "", encoding="utf-8")

    def test_it_takes_three_files(self) -> None:
        for arguments in ([], ["a", "b"], ["a", "b", "c", "d"]):
            err = io.StringIO()
            with self.subTest(arguments=arguments), contextlib.redirect_stderr(err):
                self.assertEqual(job_times.main(["job_times.py", *arguments]), 2)
            self.assertEqual(err.getvalue(), "usage: job_times.py workflow.yml jobs.jsonl near.md\n")


if __name__ == "__main__":
    unittest.main()
