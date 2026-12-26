#!/usr/bin/env python3
"""CI gate: every mutant of a StrykerJS run in web/ was caught by a test (#553, ADR 0007).

`stryker run` fails when its score is below 100 %, but the score leaves out what is no result: a mutant that
kept the test runner from working (`RuntimeError`) is neither caught nor alive, and the run stays green. This
script reads the report of the run (`reports/mutation/mutation.json`) and decides for each status:

* `Killed` and `Timeout` are caught, as with `cargo mutants` and mutmut,
* `Ignored` is a mutant with `// Stryker disable` and the proof next to it, and is only counted,
* `Survived`, `NoCoverage`, `RuntimeError`, `CompileError` and `Pending` fail, and so does a status that is not
  in this list.

A report that is missing or cannot be read fails, and so does one without any mutant, because then the run is broken.
A pull request may change only files that have none (types): with `--allow-empty` such a report passes.

    python3 scripts/ci/web_mutation_gate.py [--allow-empty] web/apps/web/reports/mutation/mutation.json

Standard library only (Python 3.11+).
"""
from __future__ import annotations

import json
import sys
from collections import Counter
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

GOOD = ("Killed", "Timeout", "Ignored")
BAD = {
    "Survived": "no test failed",
    "NoCoverage": "no test runs this code",
    "RuntimeError": "the test runner broke, so nobody knows whether a test catches it",
    "CompileError": "it was not tested, because it does not compile",
    "Pending": "it was never tested",
}
# The reason of a mutant can be a whole stack trace.
LONGEST = 500


class ReportError(Exception):
    """The report is missing or not what StrykerJS writes."""


def load(path: Path) -> dict[str, object]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        raise ReportError(f"cannot read {path}: {err}") from err
    if not isinstance(data, dict):
        raise ReportError(f"{path} is not a JSON object")
    return data


def mutants(report: Mapping[str, object]) -> list[tuple[str, Mapping[str, object]]]:
    """Every mutant of the report with the name of its file."""
    files = report.get("files")
    if not isinstance(files, dict):
        raise ReportError("the report has no files")
    found: list[tuple[str, Mapping[str, object]]] = []
    for name, file in files.items():
        entries = file.get("mutants") if isinstance(file, dict) else None
        if not isinstance(entries, list):
            raise ReportError(f"{name} has no list of mutants")
        for mutant in entries:
            if not isinstance(mutant, dict) or not isinstance(mutant.get("status"), str):
                raise ReportError(f"{name} has a mutant without a status")
            found.append((name, mutant))
    return found


def line_of(mutant: Mapping[str, Any]) -> object:
    try:
        return mutant["location"]["start"]["line"]
    except (KeyError, TypeError):
        return "?"


def problem(name: str, mutant: Mapping[str, object]) -> str | None:
    """What is wrong with this mutant, in one line; `None` when it was caught."""
    status = str(mutant["status"])
    if status in GOOD:
        return None
    text = (f"{name}:{line_of(mutant)} {status}, {BAD.get(status, 'a status that this check does not know')}: "
            f"{mutant.get('mutatorName')} -> {mutant.get('replacement')}")
    if mutant.get("statusReason"):
        text += f" | {mutant['statusReason']}"
    text = " ".join(text.split())
    return text if len(text) <= LONGEST else f"{text[:LONGEST]}..."


def main(argv: Sequence[str]) -> int:
    arguments = list(argv[1:])
    allow_empty = arguments[:1] == ["--allow-empty"]
    if allow_empty:
        del arguments[0]
    if len(arguments) != 1 or arguments[0].startswith("-"):
        print("usage: web_mutation_gate.py [--allow-empty] mutation.json", file=sys.stderr)
        return 2
    try:
        found = mutants(load(Path(arguments[0])))
    except ReportError as err:
        print(f"::error::{err}")
        return 2
    if not found:
        if allow_empty:
            print("OK: the changed files have no mutant.")
            return 0
        print("::error::no mutants were generated: the Stryker setup is broken")
        return 1
    counts = Counter(str(mutant["status"]) for _name, mutant in found)
    print(f"stryker: total {len(found)}, " + ", ".join(f"{status} {counts[status]}" for status in sorted(counts)))
    problems = [text for name, mutant in found if (text := problem(name, mutant)) is not None]
    for text in problems:
        # A workflow command decodes `%0A` and the like.
        print(f"::error::{text.replace('%', '%25')}")
    if problems:
        print(
            "Fix: add a test that fails for the mutant. A `RuntimeError` often is an error while the module loads, or in a "
            "promise that no test waits for: load the module or await the promise within a test (CONTRIBUTING.md)."
        )
        return 1
    print("OK: every mutant was caught.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
