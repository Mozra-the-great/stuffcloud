#!/usr/bin/env python3
"""Warns about every job of a workflow run that needed more than 80 % of its time limit (#563).

A job at its limit is cancelled, so the night is red although nothing is wrong. The code grows, so the times do
too: this says it while there is still room. It never fails because of a time.

The limits (`timeout-minutes`) are read from the workflow, as text because the standard library has no YAML. The times
come from the API: one JSON object per line, as `gh api --paginate .../runs/<id>/jobs --jq '.jobs[]'` prints them. The name
of a job has to begin with its id there (`miri` or `miri (unit)`), which test_deep_tests.py checks. A job that was cut
off counts, one that was skipped or still runs does not.

    python3 scripts/ci/job_times.py .github/workflows/deep-tests.yml jobs.jsonl near.md

Prints a warning for each and writes them as a Markdown list into the last file, which is empty without any.
Standard library only (Python 3.11+).
"""
from __future__ import annotations

import json
import re
import sys
from collections.abc import Iterable, Mapping, Sequence
from datetime import datetime
from pathlib import Path

# In percent of the limit.
SHARE = 80


class TimesError(Exception):
    """The workflow or the list of jobs is not what this script can read."""


def limits(workflow: str) -> dict[str, int]:
    """The time limit in minutes of every job, by its id."""
    _head, found, body = workflow.partition("\njobs:\n")
    if not found:
        raise TimesError("the workflow has no jobs")
    parts = re.split(r"^  ([\w-]+):", body, flags=re.MULTILINE)
    result = {}
    for name, text in zip(parts[1::2], parts[2::2]):
        match = re.search(r"^    timeout-minutes: (\d+)$", text, flags=re.MULTILINE)
        if match is None:
            raise TimesError(f"the job {name} has no time limit")
        result[name] = int(match[1])
    return result


def minutes(job: Mapping[str, object]) -> float | None:
    """How long the job ran; `None` when it was skipped or is not over."""
    if job.get("conclusion") in (None, "skipped"):
        return None
    try:
        start, end = (datetime.fromisoformat(str(job[key])) for key in ("started_at", "completed_at"))
    except (KeyError, ValueError) as err:
        raise TimesError(f"the job {job.get('name')} has no times: {err}") from err
    return (end - start).total_seconds() / 60


def near(jobs: Iterable[Mapping[str, object]], limit_of: Mapping[str, int]) -> list[str]:
    """A line for every job that needed more than its share of the limit, the one with the least room first."""
    found = []
    for job in jobs:
        name = str(job.get("name"))
        job_id = name.partition(" (")[0]
        if job_id not in limit_of:
            raise TimesError(f"no job of the workflow is called {name}")
        limit = limit_of[job_id]
        took = minutes(job)
        if took is not None and took * 100 > limit * SHARE:
            found.append((-took / limit, f"`{name}`: {took:.0f} of {limit} minutes"))
    return [line for _room, line in sorted(found)]


def main(argv: Sequence[str]) -> int:
    if len(argv) != 4:
        print("usage: job_times.py workflow.yml jobs.jsonl near.md", file=sys.stderr)
        return 2
    try:
        limit_of = limits(Path(argv[1]).read_text(encoding="utf-8"))
        jobs = [json.loads(line) for line in Path(argv[2]).read_text(encoding="utf-8").splitlines()]
        if not jobs:
            raise TimesError("the run has no jobs")
        found = near(jobs, limit_of)
    except (OSError, ValueError, TimesError) as err:
        print(f"::error::{err}")
        return 2
    for line in found:
        print(f"::warning title=Close to the time limit::{line}")
    if not found:
        print(f"OK: no job needed more than {SHARE} % of its time limit.")
    Path(argv[3]).write_text("".join(f"- {line}\n" for line in found), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
