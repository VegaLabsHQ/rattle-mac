#!/usr/bin/env python3
"""Prints the official test programs that are written in the Rust dialect, and all crates that they need, as JSON.

    dialect_programs.py TREE

TREE is the official `rattle/`. The BUILD.bazel files are read by `judge/suite/check_programs.py`, which runs them as Python. So this
is only for the pinned tree.
"""
from pathlib import Path
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "suite"))
import check_programs as suite

suite.RATTLE = Path(sys.argv[1])
graph = suite.Graph()
programs, crates, left_out = [], {}, {}


def is_dialect(root):
    return root.suffix == ".rs" or "#![dialect(Rust)]" in root.read_text()


def add(label):
    """Adds a crate and all below it. Dependencies come first."""
    if label in crates or label.startswith("//library/"):
        return
    crate = graph.crate(label)
    given = crate.attributes
    if given.get("cc_deps") or given.get("rust_deps"):
        raise suite.Unsupported(f"{label} calls foreign code")
    if not suite.path_of(crate.root).exists():
        raise suite.Unsupported(f"the bootstrap makes the source of {label}")
    depends = [suite.absolute(it, crate.package) for it in given.get("deps", [])]
    for below in depends:
        add(below)
    crates[label] = {
        "name": crate.name,
        "root": str(suite.path_of(crate.root).relative_to(suite.RATTLE)),
        "dependencies": (["//library/core:core"] if given.get("uses_core", True) else []) + depends,
        "edition": int(given.get("crate_edition") or 2024),
        "features": given.get("crate_features", []),
        "env": given.get("crate_env", {}),
        "debugAssertions": given.get("debug_assertions", True),
    }


for package in suite.packages_of("tests/..."):
    graph.read(package)
    for label in graph.packages[package]:
        test = graph.tests[label]
        if test.kind != "program_test" or not suite.path_of(graph.crate(label).root).exists() or not is_dialect(suite.path_of(graph.crate(label).root)):
            continue
        given = test.attributes
        # What the program is given besides its sources. `cases.c` gives none of it.
        needs = [name for name in ("arguments", "input", "loopback", "signal", "variables") if given.get(name)]
        try:
            if needs:
                raise suite.Unsupported(f"it needs {', '.join(needs)}")
            add(label)
            programs.append({"label": label, "isInterpreted": given.get("interpret", True)})
        except suite.Unsupported as reason:
            left_out[label] = str(reason)

print(json.dumps({"programs": programs, "crates": crates, "leftOut": left_out}))
