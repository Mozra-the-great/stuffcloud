#!/usr/bin/env python3
"""`edge` stays small (H-19 #104, ADR 0060, HT-11 of docs/security/hosting.md).

`edge` is the only process that the internet can reach. Whoever takes it over must find no code for accounts, uploads or the
admin area in it, and no way to the main database. So this gate reads the `Cargo.toml` files and fails when

* a crate of this workspace other than those of `OURS` can be reached from `crates/edge`, over any number of steps, or
* `crates/edge` or `crates/edge-db` has a direct dependency that is not on `REVIEWED` (`crates/core` does no I/O, and `cargo deny`
  looks at what it brings).

Dependencies, build dependencies and those for one platform count, development dependencies do not: they are in no program. A name
that a manifest changes (`package = "..."`, also in `[workspace.dependencies]`) counts as what it is.

Usage: python3 scripts/ci/check_edge_dependencies.py [repository root]
Exit code 0 when clean, 1 with one line per finding.
"""

from __future__ import annotations

import sys
import tomllib
from pathlib import Path
from typing import Any

START = "stuffcloud-edge"
# The crates of this repository that may be in `edge`. Never `stuffcloud-app` and `stuffcloud-db`.
OURS = frozenset({START, "stuffcloud-edge-db", "stuffcloud-core"})
# Everything else that they name. Before a new entry: what does it bring into the process that faces the internet?
REVIEWED = {
    START: frozenset({"argon2", "getrandom", "http-body-util", "hyper", "hyper-util", "tokio", "tracing", "tracing-subscriber"}),
    "stuffcloud-edge-db": frozenset({"rusqlite", "thiserror"}),
}


def manifest(path: Path) -> dict[str, Any]:
    with path.open("rb") as file:
        return tomllib.load(file)


def named(tables: dict[str, Any], shared: dict[str, Any]) -> set[str]:
    """The packages in the dependency tables of a manifest, by their real names."""
    found = set()
    for kind in ("dependencies", "build-dependencies"):
        for key, entry in tables.get(kind, {}).items():
            # A table, or the text of a version, which has neither word in it.
            described = shared[key] if "workspace" in entry else entry
            found.add(described["package"] if "package" in described else key)
    return found


def dependencies(crate: dict[str, Any], shared: dict[str, Any]) -> set[str]:
    """Every package that ends up in a program with this crate because the crate names it."""
    found = named(crate, shared)
    for platform in crate.get("target", {}).values():
        found |= named(platform, shared)
    return found


def check(root: Path) -> list[str]:
    shared = manifest(root / "Cargo.toml")["workspace"]["dependencies"]
    crates = {}
    for path in sorted(root.glob("crates/*/Cargo.toml")):
        crate = manifest(path)
        crates[crate["package"]["name"]] = dependencies(crate, shared)
    if START not in crates:
        return [f"there is no crate {START}"]
    findings = []
    open_, seen = [START], {START}
    while open_:
        name = open_.pop()
        for other in sorted(crates[name]):
            if other in crates:
                if other not in OURS:
                    findings.append(f"{name} depends on {other}, which must not be in edge")
                elif other not in seen:
                    seen.add(other)
                    open_.append(other)
            elif name in REVIEWED and other not in REVIEWED[name]:
                findings.append(f"{name} depends on {other}, which is not reviewed for edge")
    return sorted(findings)


def main(argv: list[str]) -> int:
    root = Path(argv[1]) if len(argv) > 1 else Path(__file__).resolve().parents[2]
    findings = check(root)
    for finding in findings:
        print(finding)
    return 1 if findings else 0


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main(sys.argv))
