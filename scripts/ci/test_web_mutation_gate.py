#!/usr/bin/env python3
"""Unit tests for web_mutation_gate.py (the pass/fail decision on a StrykerJS run, #553).

StrykerJS leaves a mutant that broke the test runner out of its score, so this gate is the only thing that
makes it red. Each status is pinned, and every report that is not one.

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

import web_mutation_gate as gate  # noqa: E402

FIX = (
    "Fix: add a test that fails for the mutant. A `RuntimeError` often is an error while the module loads, or in a "
    "promise that no test waits for: load the module or await the promise within a test (CONTRIBUTING.md).\n"
)


def mutant(status: object, line: int = 7, **more: object) -> dict[str, object]:
    location = {"start": {"line": line, "column": 1}, "end": {"line": line, "column": 9}}
    return {"id": "1", "status": status, "mutatorName": "StringLiteral", "replacement": '""', "location": location, **more}


def report(*mutants: object) -> dict[str, object]:
    return {"schemaVersion": "1.0", "files": {"src/a.ts": {"source": "", "mutants": list(mutants)}}}


def run_main(*arguments: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = gate.main(["web_mutation_gate.py", *arguments])
    return code, out.getvalue(), err.getvalue()


def run_with(data: object, *options: str) -> tuple[int, str, str]:
    with tempfile.TemporaryDirectory() as tmp:
        path = pathlib.Path(tmp) / "mutation.json"
        path.write_text(json.dumps(data), encoding="utf-8")
        return run_main(*options, str(path))


class MainTests(unittest.TestCase):
    def test_caught_and_ignored_mutants_pass(self) -> None:
        data = report(mutant("Killed"), mutant("Timeout"), mutant("Killed"), mutant("Ignored"))
        for options in ((), ("--allow-empty",)):
            with self.subTest(options=options):
                self.assertEqual(run_with(data, *options), (
                    0, "stryker: total 4, Ignored 1, Killed 2, Timeout 1\nOK: every mutant was caught.\n", ""))

    def test_every_other_status_fails(self) -> None:
        for status, meaning in (
            ("Survived", "no test failed"),
            ("NoCoverage", "no test runs this code"),
            ("RuntimeError", "the test runner broke, so nobody knows whether a test catches it"),
            ("CompileError", "it was not tested, because it does not compile"),
            ("Pending", "it was never tested"),
            ("Skipped", "a status that this check does not know"),
            ("killed", "a status that this check does not know"),
        ):
            for options in ((), ("--allow-empty",)):
                with self.subTest(status=status, options=options):
                    counts = ", ".join(sorted([f"{status} 1", "Killed 1"]))
                    self.assertEqual(run_with(report(mutant("Killed"), mutant(status)), *options), (
                        1,
                        f"stryker: total 2, {counts}\n"
                        f'::error::src/a.ts:7 {status}, {meaning}: StringLiteral -> ""\n{FIX}',
                        "",
                    ))

    def test_every_status_of_the_report_is_decided(self) -> None:
        # The schema of the reports, mutation-testing-report-schema 3.
        self.assertEqual(sorted([*gate.GOOD, *gate.BAD]), [
            "CompileError", "Ignored", "Killed", "NoCoverage", "Pending", "RuntimeError", "Survived", "Timeout"])

    def test_every_problem_of_every_file_is_listed(self) -> None:
        data = {"files": {
            "src/a.ts": {"mutants": [mutant("RuntimeError", 1), mutant("RuntimeError", 2)]},
            "src/b.ts": {"mutants": [mutant("Killed"), mutant("Survived", 3)]},
        }}
        code, out, _err = run_with(data)
        self.assertEqual(code, 1)
        self.assertEqual([line.split(",")[0] for line in out.splitlines() if line.startswith("::error::")], [
            "::error::src/a.ts:1 RuntimeError", "::error::src/a.ts:2 RuntimeError", "::error::src/b.ts:3 Survived"])

    def test_a_report_without_a_mutant_passes_only_when_that_is_allowed(self) -> None:
        for data in ({"files": {}}, report()):
            with self.subTest(data=data):
                self.assertEqual(run_with(data), (
                    1, "::error::no mutants were generated: the Stryker setup is broken\n", ""))
                self.assertEqual(run_with(data, "--allow-empty"), (0, "OK: the changed files have no mutant.\n", ""))

    def test_a_missing_report_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = str(pathlib.Path(tmp) / "absent.json")
            for options in ((), ("--allow-empty",)):
                code, out, err = run_main(*options, path)
                self.assertEqual((code, err), (2, ""))
                self.assertTrue(out.startswith(f"::error::cannot read {path}: "), out)

    def test_other_arguments_are_refused(self) -> None:
        for arguments in ((), ("a", "b"), ("--allow-empty",), ("--allow-empty", "a", "b"), ("a", "--allow-empty"), ("--other",),
                          ("--allow-empty", "--allow-empty")):
            with self.subTest(arguments=arguments):
                self.assertEqual(run_main(*arguments), (
                    2, "", "usage: web_mutation_gate.py [--allow-empty] mutation.json\n"))


class ProblemTests(unittest.TestCase):
    def text(self, **more: object) -> str:
        text = gate.problem("src/a.ts", mutant("Survived", **more))
        assert text is not None
        return text

    def test_the_reason_follows_in_the_same_line(self) -> None:
        self.assertEqual(self.text(statusReason="Error: x\n  at y"),
                         'src/a.ts:7 Survived, no test failed: StringLiteral -> "" | Error: x at y')
        self.assertEqual(self.text(statusReason=""), 'src/a.ts:7 Survived, no test failed: StringLiteral -> ""')

    def test_a_long_text_is_cut(self) -> None:
        start = "src/a.ts:7 Survived, no test failed: StringLiteral -> "
        fits = "x" * (500 - len(start))
        self.assertEqual(self.text(replacement=fits), start + fits)
        self.assertEqual(self.text(replacement=fits + "y"), f"{start}{fits}...")

    def test_a_mutant_without_a_line_is_named_all_the_same(self) -> None:
        for location in (None, {}, {"start": None}, {"start": {}}):
            with self.subTest(location=location):
                self.assertTrue(self.text(location=location).startswith("src/a.ts:? Survived, "))
        bare = {"status": "Survived"}
        self.assertEqual(gate.problem("src/a.ts", bare), "src/a.ts:? Survived, no test failed: None -> None")

    def test_a_text_of_the_report_is_no_workflow_command(self) -> None:
        code, out, _err = run_with(report(mutant("Survived", replacement="a%0A::warning::b\n::warning::c")))
        self.assertEqual(code, 1)
        self.assertIn("StringLiteral -> a%250A::warning::b ::warning::c\n", out)
        self.assertEqual([line for line in out.splitlines() if line.startswith("::warning")], [])


class ReadingTests(unittest.TestCase):
    def test_what_is_no_report_is_an_error(self) -> None:
        for data, message in (
            ({}, "the report has no files"),
            ({"files": []}, "the report has no files"),
            ({"files": {"a.ts": []}}, "a.ts has no list of mutants"),
            ({"files": {"a.ts": {}}}, "a.ts has no list of mutants"),
            ({"files": {"a.ts": {"mutants": {}}}}, "a.ts has no list of mutants"),
            (report("x"), "src/a.ts has a mutant without a status"),
            (report({}), "src/a.ts has a mutant without a status"),
            (report(mutant(None)), "src/a.ts has a mutant without a status"),
            (report(mutant("Killed"), mutant(["Killed"])), "src/a.ts has a mutant without a status"),
        ):
            with self.subTest(data=data):
                self.assertEqual(run_with(data, "--allow-empty"), (2, f"::error::{message}\n", ""))

    def test_anything_but_an_object_is_an_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "mutation.json"
            for text, message in (("[1]", f"{path} is not a JSON object"), ("{not json", f"cannot read {path}: ")):
                path.write_text(text, encoding="utf-8")
                with self.subTest(text=text), self.assertRaises(gate.ReportError) as caught:
                    gate.load(path)
                self.assertTrue(str(caught.exception).startswith(message), str(caught.exception))

    def test_the_file_is_read_as_utf8(self) -> None:
        path = pathlib.Path("mutation.json")
        with mock.patch.object(pathlib.Path, "read_text", autospec=True, return_value="{}") as spy:
            self.assertEqual(gate.load(path), {})
        spy.assert_called_once_with(path, encoding="utf-8")


if __name__ == "__main__":
    unittest.main()
