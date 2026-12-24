#!/usr/bin/env python3
"""Prints the official unit tests and all crates that they need, as JSON.

    unit_targets.py TREE

TREE is the official `rattle/`. The BUILD.bazel files are read by `check_programs.py`, which runs them as Python. So this is only
for the pinned tree.
"""
from pathlib import Path
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_programs as suite

suite.RATTLE = Path(sys.argv[1])
graph = suite.Graph()
tests, crates = [], {}


def add(label):
    """Adds a crate and all below it. Dependencies come first."""
    if label in crates:
        return
    crate = graph.crate(label)
    given = crate.attributes
    name_all = lambda key: [suite.absolute(it, crate.package) for it in given.get(key, [])]
    core = ["//library/core:core"] if given.get("uses_core", True) else []
    depends, for_tests = core + name_all("deps"), name_all("test_deps")
    for below in depends + for_tests:
        add(below)
    crates[label] = {
        "name": crate.name,
        "root": crate.root,
        "dependencies": depends,
        "testDependencies": for_tests,
        "edition": int(given.get("crate_edition") or 2024),
        "features": given.get("crate_features", []),
        "env": given.get("crate_env", {}),
        "debugAssertions": given.get("debug_assertions", True),
        "hasRust": given.get("rust_deps") is not None,
        "hasC": given.get("cc_deps") is not None,
    }


for package in suite.packages_of("..."):
    graph.read(package)
    for label in graph.packages[package]:
        test = graph.tests[label]
        if test.kind == "rattle_test":
            tested = suite.absolute(test.attributes["crate"], package)
            add(tested)
            # `bazel/run_tests.sh` takes how many seconds each test may run.
            seconds = test.attributes.get("args", [])
            tests.append({"label": label, "crate": tested, "seconds": int(seconds[0]) if seconds else None})

print(json.dumps({"tests": tests, "crates": crates}))
