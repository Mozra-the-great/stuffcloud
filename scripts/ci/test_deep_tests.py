#!/usr/bin/env python3
"""Checks of .github/workflows/deep-tests.yml that nothing else makes (#372).

The nightly run is not a required check, so what it leaves out is not noticed: a test file of
crates/core that is in no leg of `miri` never runs under Miri, and a job that `report` does not
need can be red without an issue. The workflow is read as text (the standard library has no YAML).

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import pathlib
import re
import tomllib
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW = REPO / ".github" / "workflows" / "deep-tests.yml"
CORE = REPO / "crates" / "core"


def jobs(workflow: str) -> dict[str, str]:
    """The text of every job by its id."""
    _head, found, body = workflow.partition("\njobs:\n")
    if not found:
        raise ValueError("the workflow has no jobs")
    parts = re.split(r"^  ([\w-]+):[ \t]*(?:#.*)?$", body, flags=re.MULTILINE)
    return dict(zip(parts[1::2], parts[2::2], strict=True))


def are_all(parts: list[str]) -> bool:
    """Whether these filters run every test: the first leaves out a part of the names (`--skip a`), each further one runs what
    the one before left out, and may leave out a part of that again (`a --skip b`), and the last one leaves out nothing (`b`)."""
    remaining = list(parts)
    left_out = ""
    while remaining and remaining != [left_out]:
        following = [part for part in remaining if re.fullmatch(rf"{re.escape(left_out)} ?--skip \S+", part)]
        if len(following) != 1:
            return False
        remaining.remove(following[0])
        left_out = following[0].split()[-1]
    return bool(remaining)


def miri_targets(job: str) -> list[str]:
    """What the legs run, sorted: `lib`, `doc` and the names of the integration tests. Several legs with `--lib` are one `lib`
    when their filters (`tests`) are all of the unit tests together."""
    found: list[str] = []
    parts: list[str] = []
    for leg in re.split(r"^          - leg: ", job, flags=re.MULTILINE)[1:]:
        targets = re.search(r"^            targets: (.+)$", leg, flags=re.MULTILINE)
        if targets is None:
            raise ValueError("a leg without targets")
        tests = re.search(r"^            tests: (.+)$", leg, flags=re.MULTILINE)
        words = iter(targets[1].split())
        for word in words:
            if word == "--lib" and tests:
                parts.append(tests[1])
            elif word == "--lib":
                found.append("lib")
            elif word == "--test" and tests and not tests[1].startswith("--skip "):
                raise ValueError(f"only a part of an integration test: {tests[1]}")
            elif word == "--test":
                found.append(next(words, "--test without a name"))
            else:
                raise ValueError(f"unknown target {word!r}")
        found += ["doc"] * len(re.findall(r"^            doc: true$", leg, flags=re.MULTILINE))
    if parts:
        if not are_all(parts):
            raise ValueError(f"the legs of the unit tests are not all of them: {parts}")
        found.append("lib")
    return sorted(found)


def integration_tests(crate: pathlib.Path) -> list[str]:
    """The integration tests that Cargo finds: tests/<name>.rs and tests/<name>/main.rs."""
    files = [path.stem for path in (crate / "tests").glob("*.rs")]
    directories = [path.parent.name for path in (crate / "tests").glob("*/main.rs")]
    return sorted(files + directories)


def needs(job: str) -> list[str]:
    match = re.search(r"^    needs: \[(.+)\]$", job, flags=re.MULTILINE)
    return sorted(match[1].split(", ")) if match else []


class DeepTestsWorkflow(unittest.TestCase):
    def setUp(self) -> None:
        self.jobs = jobs(WORKFLOW.read_text(encoding="utf-8"))

    def test_every_test_of_core_is_in_exactly_one_miri_leg(self) -> None:
        self.assertIn("regression", integration_tests(CORE))
        self.assertEqual(
            miri_targets(self.jobs["miri"]),
            sorted(["lib", "doc", *integration_tests(CORE)]),
            "put every file of crates/core/tests into one leg of the job `miri` in deep-tests.yml",
        )

    def test_the_name_that_a_leg_leaves_out_is_only_in_unit_tests(self) -> None:
        for part in re.findall(r"^            tests: --skip (.+)$", self.jobs["miri"], flags=re.MULTILINE):
            for path in (CORE / "tests").rglob("*.rs"):
                self.assertNotRegex(path.read_text(encoding="utf-8"), rf"\b(?:fn|mod) \w*{part}")
            self.assertTrue((CORE / "src" / f"{part}.rs").exists(), part)

    def test_core_has_no_target_that_the_file_names_do_not_show(self) -> None:
        manifest = tomllib.loads((CORE / "Cargo.toml").read_text(encoding="utf-8"))
        self.assertFalse({"test", "bin", "example", "bench"} & manifest.keys())
        self.assertFalse({"autotests", "autobins"} & manifest["package"].keys())
        for path in ("src/main.rs", "src/bin", "examples", "benches"):
            self.assertFalse((CORE / path).exists(), path)

    def test_the_legs_reach_cargo(self) -> None:
        miri = self.jobs["miri"]
        self.assertIn("TARGETS: ${{ matrix.targets }}", miri)
        self.assertIn("TESTS: ${{ matrix.tests }}", miri)
        self.assertIn('--locked "${targets[@]}" -- "${tests[@]}"\n', miri)
        self.assertIn("if: ${{ matrix.doc }}", miri)
        self.assertIn("--locked --doc", miri)

    def test_the_long_property_run_takes_every_property_test_of_core(self) -> None:
        """Cargo reads the name as a pattern, so a new file runs at night as soon as it is there."""
        self.assertIn("run: cargo test -p stuffcloud-core --all-features --locked --release --test '*properties'\n",
                      self.jobs["proptest-deep"])
        with_cases = [
            path.stem for path in sorted((CORE / "tests").rglob("*.rs"))
            if "proptest! {" in path.read_text(encoding="utf-8")
        ]
        self.assertIn("api_properties", with_cases)
        self.assertEqual([name for name in with_cases if not name.endswith("properties")], [])
        self.assertLessEqual(set(with_cases), set(integration_tests(CORE)))

    def test_the_report_needs_every_other_job(self) -> None:
        self.assertEqual(needs(self.jobs["report"]), sorted(self.jobs.keys() - {"report"}))

    def test_the_times_are_read_after_every_other_job_and_by_its_id(self) -> None:
        """job_times.py finds the limit of a job by the beginning of its name."""
        self.assertEqual(needs(self.jobs["times"]), sorted(self.jobs.keys() - {"times", "report"}))
        self.assertIn("    if: ${{ always() }}\n", self.jobs["times"])
        for name, text in self.jobs.items():
            with self.subTest(job=name):
                shown = re.findall(r"^    name: (.+)$", text, flags=re.MULTILINE)
                self.assertTrue(all(each.startswith(f"{name} (") for each in shown), shown)

    def test_the_shards_of_the_rust_mutants_are_one_whole_split(self) -> None:
        job = self.jobs["mutants-full"]
        shards = re.search(r"^        shard: \[(.+)\]$", job, flags=re.MULTILINE)
        assert shards is not None
        numbers = [int(number) for number in shards[1].split(", ")]
        self.assertEqual(numbers, list(range(len(numbers))))
        self.assertIn("SHARD: ${{ matrix.shard }}/${{ strategy.job-total }}\n", job)

    def test_only_the_report_may_write_and_it_runs_no_code_of_the_repository(self) -> None:
        writers = [name for name, text in self.jobs.items() if re.search(r": write\b", text)]
        self.assertEqual(writers, ["report"])
        self.assertNotIn("uses:", self.jobs["report"])


class Reading(unittest.TestCase):
    """The readers above notice what they are there for."""

    def test_jobs_are_split_at_their_ids(self) -> None:
        text = "on: push\njobs:\n  one:\n    steps: a\n  two-b: # why\n    steps: b\n"
        self.assertEqual(jobs(text), {"one": "\n    steps: a\n", "two-b": "\n    steps: b\n"})
        with self.assertRaises(ValueError):
            jobs("on: push\n")

    def test_targets_of_all_legs_are_listed_with_repetitions(self) -> None:
        job = (
            "          - leg: a\n            targets: --lib --test x\n            doc: true\n"
            "          - leg: b\n            targets: --test y --test x\n"
        )
        self.assertEqual(miri_targets(job), ["doc", "lib", "x", "x", "y"])
        self.assertEqual(miri_targets("    steps:\n"), [])
        for broken in ("          - leg: a\n            targets: --tests\n", "          - leg: a\n"):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                miri_targets(broken)

    def test_the_unit_tests_may_be_several_legs_that_are_all_of_them(self) -> None:
        def legs(*tests: str) -> str:
            return "".join(f"          - leg: x\n            targets: --lib\n            tests: {part}\n" for part in tests)

        self.assertEqual(miri_targets(legs("--skip a::", "a::")), ["lib"])
        self.assertEqual(miri_targets(legs("a::", "--skip a::")), ["lib"])
        self.assertEqual(miri_targets(legs("a:: --skip b::", "b::", "--skip a::")), ["lib"])
        for broken in (["--skip a::", "a:: --skip b::"], ["--skip a::", "a:: --skip b::", "a::"],
                       ["--skip a::", "b:: --skip c::", "c::"], ["--skip a::", "a::", "b::"],
                       ["--skip a::", "a:: --skip b::", "b::", "b::"], ["a:: --skip b::", "b::"],
                       ["a::"], ["--skip a::"], ["--skip a::", "b::"], ["--skip a::", "a::", "a::"], ["a::", "a::"],
                       ["--skip a:: --skip b::", "a:: --skip b::"]):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                miri_targets(legs(*broken))
        with self.assertRaises(ValueError):
            miri_targets(legs("a::").replace("--lib", "--test x"))

    def test_needs_are_listed(self) -> None:
        self.assertEqual(needs("    needs: [b, a]\n"), ["a", "b"])
        self.assertEqual(needs("    steps:\n"), [])


if __name__ == "__main__":
    unittest.main()
