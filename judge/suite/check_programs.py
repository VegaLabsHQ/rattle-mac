#!/usr/bin/env python3
# Modified by VegaLabs from openrattleorg/rattle (Apache-2.0). ORIGINS.md has the original.
"""Runs the tests of the official source without Bazel, on macOS with our compiler or on x86-64 Linux with the official one.

    check_programs.py --tree FOLDER --backend arm64|x86 --compiler FILE [OPTION]... [PACKAGE | PACKAGE:TEST | PACKAGE/...]...

It reads the BUILD.bazel files, so a new test is run here with no other change. Each program_test is built, run, and
compared with its expected status and output: with `arm64` by `vrc` at -O1 and at -O3, and with `x86` by the official
compiler at the levels that Bazel builds it at. Its MIR is also interpreted, each errors_test is compiled, and each
rattle_test runs every #[test] function in a process of its own (with `arm64`, `unit.ts` does that instead).

What a program's verdict checks is not run here: every program is built with no proofs. A rule that this can't run is
in NOT_RUN with the reason. A rule that is in neither place is an error, so no test is left out without a word.

A test that can't pass on macOS is in the file of --exceptions, with the kind of its reason. Programs of our own check there
what such tests would have: they are in twins/BUILD.bazel, and are run like the official ones.

The files are run as Python, so FOLDER/rattle has to be the pinned official source, which is checked first. It may
also have the folder build/, with what the bootstrap generates.

This was changed from rattle/bootstrap/macos/check_programs.py of openrattleorg/rattle (Apache-2.0). ORIGINS.md has the commit.
"""
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
import argparse
import ast
import fnmatch
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import traceback

BUILD_PROGRAM = Path(__file__).resolve().parents[1] / "lib/build.ts"
# C files that take the place of official ones on macOS: FOLDER_FILE for the FILE of a package FOLDER. The reasons are in each.
TWINS = Path(__file__).resolve().parent / "twins"
# The official rattle/ folder. The command line gives it.
RATTLE = None
# What git calls that folder in the pinned commit 3237c1496b.
PINNED = "2000144385f657df9884c1502f07d23242dbbdf6"
# Two of the official programs have taken more than 60 on a busy computer.
SECONDS = 600
BUILD_SECONDS = 600
# What a program_test may ask of the linker, in bytes.
SIZES = ("foreign_stack", "stack_size", "table_space")
# What the official compiler reserves for tables if a program doesn't say (DEFAULT_TABLE_SPACE_BYTES in compiler/limits).
TABLE_SPACE = 256 << 20
# The package of our own programs, which run.ts links into the tree. The official tree has nothing there.
TWIN_PACKAGE = "build/twins"

# The macros and rules that are run or read here, by the file that a BUILD.bazel loads them from. Other files have
# some of the same name.
RULES = {
    "//bazel:rules.bzl": ("rattle_library", "rattle_binary", "rattle_test"),
    "//compiler/backend/abi/tables/listings:defs.bzl": ("printed_crate",),
    "//tests:defs.bzl": ("program_test", "errors_test"),
    "@rules_cc//cc:cc_library.bzl": ("cc_library",),
}
# These macros declare a test that is named NAME_test.
SUFFIXED = ("antt_library", "joined_test", "printing_test", "unit_tests")
# Why the other tests aren't run.
NOT_RUN = {
    "antt_library": "it checks a library of the logic, which has no code",
    "imports_test": "it looks at the symbols of an ELF object",
    "joined_test": "it adds a library to an ELF image that the system's linker made",
    "logic_test": "it checks which modules of the logic there are, and has no code",
    "printing_test": "it prints a file of the compiler's own source, so it tests a generator",
    "program_test of //compiler/typeck/tests:defs.bzl": "it runs a part of the compiler on files that Bazel lays out",
    "proves_test": "it reads Bazel's graph of actions",
    "realigned_test": "it changes the alignment in an ELF object",
    "rust_test": "it is Rust code of the official build, which rustc compiles",
    "sh_test": "it is a script that runs what Bazel has built",
    "stack_test": "it measures the frames of x86-64 code",
    "theorem_test": "it proves a crate, which judge/proof does",
    "trusted_test": "it reads which files the proofs trust",
    "verdict_test": "it proves a program, which judge/proof does",
    "with_sources_test": "it runs the compiler's own proofs",
}
# The tests of the other rules that aren't run either, by the backend. The code says why. One that isn't here and can't be run is a
# failure, so no change makes fewer tests run without a word. One that is here and is run is an error too.
UNRUN = {
    "arm64": (
        # Bazel runs them only when they are named: they need a network of their own, or are large.
        "//library/std/tests/system/dns:server.o?", "//tests/buffer_lists/messages:messages.o?", "//tests/ffi/closed_peer:closed_peer.o?",
        "//tests/library/net:sockets.o?", "//tests/library/net:empty.o?", "//tests/library/net:options.o?", "//tests/library/net:threads.o?",
        "//tests/programs/linux/options:options.o?", "//tests/programs/linux/sockets:sockets.o?", "//tests/programs/linux/tcp:tcp.o?",
        "//tests/config:large_code.o?", "//tests/config:large_code_optimized.o?", "//tests/config:large_data.o?",
        "//tests/config:large_data_optimized.o?", "//tests/ffi/large:large.o?", "//tests/ffi/large_values:large_values.o?",
    ),
    "x86": (
        # They call foreign code.
        "//tests/config:hosted_*", "//tests/programs/assuming:assuming*_test", "//compiler/antt/tests:antt_tests_run",
        "//compiler/proving/drafts/tests:drafts_tests_run",
        *(f"//tests/ffi/{it}_test" for it in (
            "arguments:arguments*", "callbacks:callbacks*", "called:called*", "chosen_reserve:chosen_reserve*", "closed_peer:closed_peer*",
            "early:early*", "endless:endless*", "environment:cleared*", "environment:replaced*", "exit:exit*", "forged:forged*",
            "large:large*", "large_values:large_values*", "late_return:late_return*", "libc:libc*", "main_ends:main_ends*",
            "overflow:overflow*", "reserve:reserve*", "rust:rust*", "rust/handles:handles*", "signals:signals*", "threads:threads*",
            "transparent:transparent*", "two_words:two_words*", "values:values*", "verdict:verdict*", "wide_results:wide_results*")),
        # Bazel runs them only when they are named, or generates their input. The names of the levels keep other programs out whose
        # names start like these.
        *(f"//{it}{level}_test" for level in ("", ".baseline", ".o3", ".o3_crates") for it in (
            "library/std/tests/system/dns:server", "tests/buffer_lists/messages:messages", "tests/library/net:sockets", "tests/library/net:empty",
            "tests/library/net:options", "tests/library/net:threads", "tests/programs/linux/options:options",
            "tests/programs/linux/sockets:sockets", "tests/programs/linux/tcp:tcp", "tests/config:large_code",
            "tests/config:large_code_optimized", "tests/config:large_data", "tests/config:large_data_optimized",
            "tests/programs/assembly/avx512:avx512", "tests/programs/assembly/avx512_copies:avx512_copies",
            "tests/programs/assembly/avx512_instructions:avx512_instructions", "tests/programs/assembly/floats:floats",
            "tests/programs/quadratic/solve:solve")),
    ),
}
# Why a test may be in the file of --exceptions. Of the first two kinds each has a twin, or a reason why it can't have one.
TWINNED = ("macos-cannot", "linux-only-call")
KINDS = (*TWINNED, "x86-assembly-or-elf", "bazel-only", "types-at-run-time")
# All that make types as they run. We copy a function for each list of its types, as rustc does, so these can't be built.
# Only these five may be left out. Another one needs a review.
MAKE_TYPES = (
    "//compiler/backend/abi/tables/tests/nested_openings:nested_openings", "//compiler/backend/abi/tables/tests/races:races",
    "//tests/config:tables_fit", "//tests/config:tables_overflow", "//tests/ffi/signals:signals")
# All that may be left out though macOS can run them, since they end in one way at one time and in another at the next.
BY_CHANCE = ("//library/std/tests/threads/left_stacks:left_stacks",)
# The crates that vrc knows without a manifest. Others below library/ are crates like any other.
STANDARD = ("core", "os", "access", "heap", "global", "alloc", "std")
# How this ends if something is wrong with a test. Python itself ends with 1 if this script fails.
WRONG = 3


@dataclass
class Crate:
    label: str
    root: str
    is_binary: bool
    attributes: dict
    sources: list = field(default_factory=list)

    @property
    def name(self):
        return self.label.rpartition(":")[2].partition(".")[0]

    @property
    def package(self):
        return self.label[2:].partition(":")[0]


@dataclass
class Test:
    label: str
    kind: str
    attributes: dict


@dataclass
class Known:
    """Why a check is known to fail, or not to be run."""
    reason: str
    kind: str = None
    # A part of what the failure says, by which it is told from others. None if the check can't even be run.
    says: str = None
    # Why it isn't run, though it could be: it would end in one way at one time and in another at the next.
    not_run: str = None


class Unsupported(Exception):
    """Why a test can't be run here."""


class Deferred(Exception):
    """What runs a test in place of this script."""


class Failure(Exception):
    pass


class WrongOutput(Failure):
    """All went well but for what was written."""


@dataclass
class Expected:
    """How a program or the compiler has to end, and what it has to write."""
    status: int
    output: bytes


@dataclass
class Check:
    name: str
    test: Test
    # Takes a scratch folder and what is expected, and may give a note. None if this kind of test isn't run.
    run: object
    expected: Expected = None


def run_limited(words, seconds, **options):
    """Like subprocess.run, but what runs past its time is ended with everything that it started. What it writes goes to files: the
    guard sees how much that is, and a pipe would fill the memory of this process."""
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as errors:
        options = {"stdin": subprocess.DEVNULL, "stdout": output, "stderr": errors, **options}
        with subprocess.Popen(words, start_new_session=True, **options) as process:
            try:
                process.wait(seconds)
            except BaseException:
                os.killpg(process.pid, signal.SIGKILL)
                raise
        output.seek(0)
        errors.seek(0)
        return subprocess.CompletedProcess(words, process.returncode, output.read(), errors.read())


def git_id(kind, data):
    """What git calls an object."""
    return hashlib.sha1(b"%s %d\0" % (kind, len(data)) + data).digest()


def tree_id(folder, is_top=False):
    """What git calls a folder. At the top, build/ is left out, and a link to another folder of the source is that folder."""
    entries = []
    for entry in os.scandir(folder):
        name = os.fsencode(entry.name)
        if is_top and entry.name == "build":
            continue
        if entry.is_symlink() and not is_top:
            entries.append((name, b"120000 " + name, git_id(b"blob", os.fsencode(os.readlink(entry.path)))))
        elif entry.is_dir():
            # Git sorts a folder as if its name ended with a slash.
            entries.append((name + b"/", b"40000 " + name, tree_id(entry.path)))
        else:
            mode = b"100755 " if entry.stat().st_mode & 0o100 else b"100644 "
            entries.append((name, mode + name, git_id(b"blob", Path(entry.path).read_bytes())))
    return git_id(b"tree", b"".join(words + b"\0" + own for _, words, own in sorted(entries)))


def use_tree(tree):
    """Takes the official source from this folder. Its files are run as Python, so it has to be the pinned one."""
    global RATTLE
    RATTLE = Path(tree).resolve() / "rattle"
    found = tree_id(RATTLE, is_top=True).hex()
    if found != PINNED:
        sys.exit(f"{RATTLE} is not the pinned official source: git calls it {found}, not {PINNED}")


def absolute(label, package):
    """A label with its package and its name, like //library/std:std."""
    label = str(label)
    if label.startswith("@"):
        raise Unsupported(f"needs {label}, which Bazel fetches")
    if label.startswith(":"):
        return f"//{package}{label}"
    if not label.startswith("//"):
        return f"//{package}:{label}"
    return label if ":" in label else f"{label}:{label.rpartition('/')[2]}"


def path_of(label):
    package, _, name = label[2:].partition(":")
    return RATTLE / package / name


class Graph:
    """The targets of the BUILD.bazel files, read as they are named."""

    def __init__(self):
        self.crates, self.tests, self.packages, self.foreign = {}, {}, {}, {}
        # The command of the genrule that makes a file, and all files that this makes, by the file's label.
        self.generated = {}

    def crate(self, label):
        self.read(label[2:].partition(":")[0])
        if label not in self.crates:
            raise Unsupported(f"needs {label}, which is no rattle crate")
        return self.crates[label]

    def read(self, package):
        if package in self.packages:
            return
        self.packages[package] = []
        folder = RATTLE / package
        scope = _Scope(self, package, folder)
        file = folder / "BUILD.bazel"
        if file.exists():
            # Starlark's syntax is a part of Python's.
            exec(compile(file.read_text(), str(file), "exec"), scope)


class _Scope(dict):
    """The names that a BUILD.bazel file can use. A rule that this script doesn't know is a test that it can't run."""

    def __init__(self, graph, package, folder):
        super().__init__()
        self.graph, self.package, self.folder = graph, package, folder
        self["__builtins__"] = {name: getattr(__import__("builtins"), name) for name in (
            "True", "False", "None", "dict", "enumerate", "len", "list", "max", "min", "range", "repr", "sorted", "str",
            "tuple", "zip")}
        self["load"] = self.load
        self["glob"] = self.glob
        self["package"] = self["exports_files"] = lambda *_, **__: None
        self["package_name"] = lambda: package
        self["genrule"] = self.genrule
        self["select"] = _usual

    def __missing__(self, name):
        """A rule that every BUILD.bazel file can use without loading it."""
        if name.startswith("__") or name in self["__builtins__"]:
            raise KeyError(name)
        return self.other(name)

    def load(self, file, *names, **renamed):
        """Binds the constants that a .bzl file gives, and its rules."""
        file = file if file.startswith("@") else absolute(file, self.package)
        for name, original in {**{it: it for it in names}, **renamed}.items():
            if original.isupper():
                self[name] = _constant(path_of(file), original)
            elif original in RULES.get(file, ()):
                self[name] = getattr(self, original)
            else:
                is_namesake = any(original in own for own in RULES.values())
                self[name] = self.other(f"{original} of {file}" if is_namesake else original)

    def other(self, kind):
        """A rule or macro that this script doesn't know. It matters only if it declares a test."""
        return lambda *_, **attributes: self.test(kind, attributes) or ""

    def glob(self, include, exclude=(), **_):
        found = []
        for file in sorted(self.folder.rglob("*")):
            path = file.relative_to(self.folder).as_posix()
            if file.is_file() and any(_matches(path, it) for it in include) and not any(_matches(path, it) for it in exclude):
                found.append(path)
        return found

    def label(self, name):
        return f"//{self.package}:{name}"

    def test(self, kind, attributes):
        name = attributes.get("name")
        if kind in SUFFIXED:
            name += "_test"
        if name and (kind in SUFFIXED or kind.partition(" ")[0].endswith("_test")):
            self.graph.tests[self.label(name)] = Test(self.label(name), kind, attributes)
            self.graph.packages[self.package].append(self.label(name))

    def crate(self, stem, attributes):
        name = attributes["name"]
        root = attributes.get("root")
        if not root:
            root = next((stem + end for end in (".rs", ".rt") if (self.folder / (stem + end)).exists()), stem + ".rt")
        crate = Crate(self.label(name), absolute(root, self.package) if not str(root).startswith("@") else root,
                      stem == "src/main", attributes)
        self.graph.crates[crate.label] = crate

    def rattle_library(self, **attributes):
        self.crate("src/lib", attributes)

    def printed_crate(self, **attributes):
        """Its source is one that generate_sources.py makes."""
        self.crate("src/lib", attributes | {"const_eval": True})

    def rattle_binary(self, **attributes):
        self.crate("src/main", attributes)

    def program_test(self, **attributes):
        self.crate("src/main", attributes)
        self.test("program_test", attributes)

    def cc_library(self, **attributes):
        self.graph.foreign[self.label(attributes["name"])] = [absolute(it, self.package) for it in attributes["srcs"]]

    def errors_test(self, **attributes):
        self.test("errors_test", attributes)

    def genrule(self, **attributes):
        """A rule that every BUILD.bazel file has: a command of the shell that writes files."""
        for name in attributes["outs"]:
            self.graph.generated[self.label(name)] = attributes["cmd"], attributes["outs"]

    def rattle_test(self, **attributes):
        self.test("rattle_test", attributes)


def _constant(file, name):
    for statement in ast.parse(file.read_text()).body:
        if isinstance(statement, ast.Assign) and statement.targets[0].id == name:
            return eval(ast.unparse(statement.value), {"__builtins__": {}, "select": _usual})
    raise KeyError(f"{file} has no constant {name}")


def _usual(choices):
    return choices["//conditions:default"]


def _matches(path, pattern):
    """Whether a glob has the path. ** is any number of folders, and * is a part of one name."""
    parts = re.split(r"(\*\*/|\*\*|\*)", pattern)
    regex = "".join({"**/": "(?:.*/)?", "**": ".*", "*": "[^/]*"}.get(it, re.escape(it)) for it in parts)
    return re.fullmatch(regex, path) is not None


def crate_words(crate, library, is_tested=False):
    given, name = crate.attributes, crate.name
    words = ["--library-crates", ",".join(library)] if library else []
    for feature in given.get("crate_features", []):
        words += ["--feature", f"{name}/{feature}"]
    if not given.get("debug_assertions", True):
        words += ["--no-debug-assertions", name]
    if given.get("crate_edition"):
        words += ["--edition", f"{name}/{given['crate_edition']}"]
    for variable, value in given.get("crate_env", {}).items():
        words += ["--env", f"{name}/{variable}={value}"]
    return words + (["--tests"] if is_tested else [])


def root_of(crate):
    """The file of a crate's root module. The bootstrap generates some."""
    root = path_of(crate.root)
    if root.exists():
        return root
    generated = RATTLE / "build" / root.relative_to(RATTLE)
    if not generated.exists():
        raise Unsupported(f"its source {crate.root} is generated by Bazel")
    return generated


def is_library(crate):
    return crate.package == f"library/{crate.name}"


@dataclass
class Built:
    """A crate with its files, and every crate below it, with dependencies first."""
    crate: Crate
    stem: Path
    key: str
    direct: list
    below: list
    is_tested: bool = False
    lists_tests: bool = False

    @property
    def all(self):
        return self.below + [self]


class Builder:
    def __init__(self, backend, compiler, cache, threads, seconds=BUILD_SECONDS, guard=(), address_space=0):
        self.backend, self.compiler, self.cache, self.threads, self.seconds = backend, compiler, cache, threads, seconds
        # The KiB of addresses that a program of macOS has before it asks for any.
        self.address_space = address_space
        # What starts each program, with its arguments. On macOS that ends one that takes too much of the computer.
        self.guard = guard
        self.graph = Graph()
        self.identity = hashlib.sha256(compiler.read_bytes()).hexdigest()
        self.lock, self.done = threading.Lock(), {}

    def once(self, key, make):
        """What make() returns or raises, from the first of the threads that ask."""
        with self.lock:
            event = self.done.get(key)
            is_first = event is None
            if is_first:
                event = self.done[key] = [threading.Event(), None, None]
        if is_first:
            try:
                event[1] = make()
            except Exception as error:
                event[2] = error
            event[0].set()
        event[0].wait()
        if event[2]:
            raise event[2]
        return event[1]

    def run(self, words, seconds, what, **options):
        """Runs a program within the limits of the guard."""
        try:
            return run_limited([*self.guard, *map(str, words)], seconds, **options)
        except subprocess.TimeoutExpired:
            raise Failure(f"{what} ran for {seconds} seconds")

    def step(self, words, output):
        """Runs the compiler. Its output appears whole or not at all."""
        partial, what = output.with_name(output.name + ".partial"), f"the {words[0]} step"
        run = self.run([self.compiler, *words, "--output", partial], self.seconds, what, cwd=RATTLE, stderr=subprocess.STDOUT)
        if run.returncode:
            raise Failure(f"{what} ended with {run.returncode}: {shown(run.stdout)}")
        partial.rename(output)

    def files(self, crate, is_tested, deps):
        root = root_of(crate)
        digest = hashlib.sha256(f"{self.identity} {crate.label} {is_tested} {sorted(crate.attributes.items(), key=str)} {crate_words(crate, [])}".encode())
        for dep in deps:
            digest.update(dep.key.encode())
        folder = root.parent
        for file in sorted(it for it in folder.rglob("*") if it.is_file()):
            digest.update(str(file.relative_to(folder)).encode() + b"\0" + hashlib.sha256(file.read_bytes()).digest())
        return root, digest.hexdigest()

    def crate(self, label, is_tested=False):
        return self.once(("crate", label, is_tested), lambda: self._crate(label, is_tested))

    def _crate(self, label, is_tested):
        crate = self.graph.crate(label)
        given = crate.attributes
        if given.get("cc_deps") is not None or given.get("rust_deps") is not None:
            raise Unsupported("it calls foreign code, which Bazel has the system's linker add to an ELF image")
        labels = [absolute(it, crate.package) for it in list(given.get("deps", [])) + (given.get("test_deps", []) if is_tested else [])]
        if given.get("uses_core", True):
            labels.insert(0, "//library/core:core")
        return self.make(crate, [self.crate(it) for it in dict.fromkeys(labels)], is_tested)

    def make(self, crate, direct, is_tested=False, lists_tests=False):
        below = list({id(it): it for dep in direct for it in dep.all}.values())
        names = {}
        for it in below:
            if names.setdefault(it.crate.name, it) is not it:
                raise Failure(f"two crates are named {it.crate.name}")
        root, key = self.files(crate, is_tested, direct)
        built = Built(crate, self.cache / f"{crate.name}-{key[:24]}" / crate.name, key, direct, below, is_tested, lists_tests)
        built.root = root
        built.stem.parent.mkdir(parents=True, exist_ok=True)
        self.source_step(built, "interface", ".rti")
        return built

    def source_step(self, built, step, extension, options=()):
        output = Path(f"{built.stem}{extension}")

        def make():
            if output.exists():
                return
            library = [built.crate.name] if is_library(built.crate) else []
            words = [step, "--crate-name", built.crate.name, "--threads", self.threads, *crate_words(built.crate, library, built.is_tested), *options]
            for dep in built.direct:
                words += ["--interface", f"{dep.stem}.rti"]
                if step in ("interface", "bodies", "object", "test-list") or built.crate.attributes.get("const_eval"):
                    words += ["--codegen-interface", f"{dep.stem}.rtc"]
            if step == "interface":
                words += ["--codegen-output", f"{built.stem}.rtc"]
            if step == "bodies":
                words += ["--export-output", f"{built.stem}.rtg"]
            self.step([*words, built.root], output)

        self.once((str(built.stem), step), make)
        return output

    def optimized(self, built, options, below):
        """A crate's object that is made of its MIR and of this kind of file of each crate below it."""
        output = Path(f"{built.stem}.rts")

        def make():
            if output.exists():
                return
            bodies = self.source_step(built, "bodies", ".rtb")
            for it in built.below:
                self.source_step(it, "bodies", ".rtb")
            library = [built.crate.name] if is_library(built.crate) else []
            words = ["object", "--crate-name", built.crate.name, "--threads", self.threads, *crate_words(built.crate, library, built.is_tested)]
            self.step([*words, *options, bodies, *(f"{it.stem}{below}" for it in built.below)], output)

        self.once((str(built.stem), "optimized"), make)
        return output

    def compiled(self, built, level):
        """Makes what `build` reads of a crate that is already compiled, as _compile in bazel/rules.bzl does. At O3 that is its MIR, and
        otherwise an object. Those of the standard library are always at O3."""
        self.source_step(built, "bodies", ".rtb")
        if "-O3" in level:
            return
        if is_library(built.crate) and not built.is_tested:
            optimized = self.optimized(built, ["-O3"], ".rtb")
            baseline = Path(f"{built.stem}.rto")
            if not baseline.exists():
                # Other threads may be here too.
                partial = baseline.with_name(f"{baseline.name}.{threading.get_ident()}")
                os.link(optimized, partial)
                partial.replace(baseline)
        elif "--baseline" in level:
            self.source_step(built, "object", ".rto", ["--baseline"])
        else:
            self.optimized(built, level_words({"fuel": built.crate.attributes.get("fuel", -1)}), ".rtg")

    def manifest(self, label):
        """Writes the vrc.json of a program, and gives its path. In its folder all sources have the paths that they have under Bazel."""
        crates, c = {}, []

        def add(label):
            """Describes a crate and all below it, and gives its name."""
            crate = self.graph.crate(label)
            given = crate.attributes
            if is_library(crate) and crate.name in STANDARD:
                return crate.name
            if crate.name in crates:
                if crates[crate.name][0] != label:
                    raise Failure(f"two crates are named {crate.name}")
                return crate.name
            if given.get("rust_deps") is not None:
                raise Unsupported("it calls functions that are written in Rust, which vrc doesn't link")
            crates[crate.name] = label, None
            below = [absolute(it, crate.package) for it in given.get("deps", [])]
            names = [add(it) for it in dict.fromkeys((["//library/core:core"] if given.get("uses_core", True) else []) + below)]
            for library in given.get("cc_deps") or []:
                files = self.graph.foreign.get(absolute(library, crate.package))
                if files is None:
                    raise Unsupported(f"it needs {library}, which is no cc_library")
                c.extend(files)
            crates[crate.name] = label, {
                "name": crate.name, "root": root_of(crate).relative_to(RATTLE).as_posix(), "dependencies": names,
                "edition": int(given.get("crate_edition") or 2024), "features": given.get("crate_features", []),
                "env": given.get("crate_env", {}), "debugAssertions": given.get("debug_assertions", True), "library": not crate.is_binary}
            return crate.name

        name = add(label)
        folder = self.cache / re.sub(r"\W+", "-", label[2:])
        folder.mkdir(parents=True, exist_ok=True)
        links = {source.name: source for source in RATTLE.iterdir()}
        for index, it in enumerate(c):
            official = path_of(it)
            twin = TWINS / f"{official.parent.name}_{official.name}"
            c[index] = twin.name if twin.exists() else official.relative_to(RATTLE).as_posix()
            if twin.exists():
                # It may include the official one.
                links.update({twin.name: twin, official.name: official})
        for name_of_link, source in links.items():
            link = folder / name_of_link
            if not link.is_symlink():
                link.symlink_to(source)
        file = folder / "vrc.json"
        file.write_text(json.dumps({
            "format": 1, "program": name, "target": "aarch64-macos", "minimumSystem": "14.4", "crates": [it for _, it in crates.values()],
            "link": {"c": list(dict.fromkeys(c)), "frameworks": [], "archives": [], "bundle": None}, "axioms": []}, indent=1) + "\n")
        return file

    def file(self, label):
        """The path of a file of the tests. Bazel generates a few, with nothing but the shell. Those are only made here for our compiler:
        the runs with the official one have left them out."""
        if self.backend != "arm64" or label not in self.graph.generated:
            return path_of(label)
        package, _, name = label[2:].partition(":")
        folder = self.cache / "generated" / package

        def make():
            folder.mkdir(parents=True, exist_ok=True)
            command, names = self.graph.generated[label]
            for it in names:
                command = command.replace(f"$(location {it})", f"'{folder / it}'")
            # A dollar that is there twice is one for the shell.
            if re.search(r"(?<!\$)\$\(", command):
                raise Unsupported(f"{label} is generated from what only Bazel knows")
            run = self.run(["/bin/sh", "-ec", command.replace("$$", "$")], self.seconds, "a genrule")
            if run.returncode:
                raise Failure(f"the genrule of {label} ended with {run.returncode}: {shown(run.stderr)}")

        self.once(("generated", package, self.graph.generated[label][0]), make)
        return folder / name

    def native_program(self, label, level):
        """An executable for macOS, from the same function as those of all other judges."""
        manifest = self.once(("manifest", label), lambda: self.manifest(label))
        output = manifest.parent / level / "program"
        output.parent.mkdir(exist_ok=True)
        # Whoever starts this has brought the toolchain up to date, which would take longer than most programs.
        vrc = self.compiler.with_name("vrc")
        words = ["/usr/bin/env", "node", BUILD_PROGRAM, "--manifest", manifest, "--level", level, "--out", output, "--vrc", vrc]
        run = self.run(words, self.seconds, "the build")
        if run.returncode:
            raise Failure(f"the build ended with {run.returncode}: {shown(run.stderr)}")
        return output

    def program(self, built, level):
        """An executable for Linux. The crates below are already built, and each has its files beside its .rti."""
        name = "-".join(it.strip("-") for it in level) or "dev"
        output = Path(f"{built.stem}.{name}")

        def make():
            if output.exists():
                return
            given = built.crate.attributes
            # `build` can't list the tests of a crate's dependencies, so it is given the harness as these steps leave it.
            for it in built.all if built.lists_tests else built.below:
                self.compiled(it, level)
            library = [it.crate.name for it in built.all if is_library(it.crate)]
            words = ["build", "--unproved", *level, "--crate-name", built.crate.name,
                     "--threads", self.threads, *crate_words(built.crate, library, built.is_tested)]
            for option in SIZES:
                if given.get(option):
                    words += ["--" + option.replace("_", "-"), given[option]]
            for it in built.all:
                root = built.root if it is built and not built.lists_tests else f"{it.stem}.rti"
                words.append(",".join([f"{it.crate.name}={root}", *(dep.crate.name for dep in it.direct)]))
            self.step(words, output)

        self.once((str(built.stem), name), make)
        return output


def shown(data, most=1500):
    text = data.decode(errors="replace").strip()
    return text if len(text) <= most else text[:most // 2] + "\n...\n" + text[-most // 2:]


def level_words(given):
    if given.get("baseline"):
        return ["--baseline"]
    if given.get("o3"):
        return ["-O3", *(["--whole-program"] if given.get("whole_program") else []),
                *([] if given.get("fallback", False) else ["--no-fallback"])]
    return ["--fuel", str(given["fuel"])] if given.get("fuel", -1) != -1 else []


def expected_of(builder, test):
    """What the program of a program_test does."""
    given, package = test.attributes, test.label[2:].partition(":")[0]
    output = given.get("output")
    file = builder.file(absolute(output, package)) if output else None
    # Those that Bazel generates may not be here. Then the check says so.
    return Expected(given.get("status", 0), file.read_bytes() if file and file.exists() else b"")


def limits_of(builder, given):
    """What `ulimit` gets. A test counts all addresses of a Linux process with -v. macOS counts them too, but each of its processes has
    hundreds of GiB from the start, and it refuses a limit below that. So there a program gets as much more as it has left on Linux,
    once the official compiler's code has mapped the space for tables and the stack of the first thread."""
    limits = given.get("ulimits", ["-s 8192"])
    if builder.backend != "arm64":
        return limits
    stack = next((it.split()[1] for it in limits if it.startswith("-s ")), "8192")
    used = (int(given.get("table_space") or TABLE_SPACE) >> 10) + (int(stack) if stack != "unlimited" else 0)
    return [f"-v {builder.address_space + int(it.split()[1]) - used}" if it.startswith("-v ") else it for it in limits]


def run_program(builder, executable, test, scratch, expected):
    """The script of _run_test in tests/defs.bzl. The program gets the path and the folder that it has under Bazel."""
    given, package = test.attributes, test.label[2:].partition(":")[0]
    here, temporary = scratch / "runfiles", scratch / "tmp"
    program = here / package / given["name"]
    program.parent.mkdir(parents=True)
    temporary.mkdir()
    # macOS would look for seconds at a copy, since it is new. On Linux a copy can't start while another thread's child still has it open.
    os.link(executable, program)
    for it in (given.get("input"), given.get("output")):
        if it and not builder.file(absolute(it, package)).exists():
            raise Unsupported(f"its {it} is generated by Bazel")
    # One file may be both the input and the output, and a copy of a file that can't be written can't be written again.
    for it in dict.fromkeys([given.get("input"), given.get("output"), *given.get("data", [])]):
        label = absolute(it, package) if it else None
        file = builder.file(label) if it else None
        if file and file.is_file():
            place = here / label[2:].replace(":", "/")
            place.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(file, place)
    find = lambda it: builder.file(absolute(it, package)) if it else Path("/dev/null")
    quoted = " ".join(f"'{it}'" for it in given.get("arguments", [])) or '"$TEST_TMPDIR"'
    limits = "".join(f"ulimit {it} || exit 99\n" for it in limits_of(builder, given))
    variables = "".join(f"{name}='{value}' " for name, value in given.get("variables", {}).items())
    script = f"{limits}{variables}{program.relative_to(here)} {quoted} < {find(given.get('input'))} > \"$TEST_TMPDIR/output\""
    if given.get("signal"):
        script += f""" &
while [ ! -s "$TEST_TMPDIR/output" ] && kill -0 $!; do sleep 0.01; done
kill -{given['signal']} $!
wait $!"""
    environment = {"PATH": "/usr/bin:/bin", "TEST_TMPDIR": str(temporary), "HOME": str(temporary), "LC_ALL": "C"}
    run = builder.run(["/bin/sh", "-c", script + "\nexit $?"], SECONDS, "the program", cwd=here, env=environment)
    output = (temporary / "output").read_bytes() if (temporary / "output").exists() else b""
    if run.returncode != expected.status:
        raise Failure(f"exited with {run.returncode}, not {expected.status}: {shown(output, 300)}\n{shown(run.stderr, 600)}")
    if output != expected.output:
        raise WrongOutput(f"wrote {shown(output, 600)!r}, not {shown(expected.output, 600)!r}")


def check_interpreter(builder, built, scratch, expected):
    files = [builder.source_step(it, "mir", ".rtm") for it in built.all]
    words = [builder.compiler, "interpret", "--crate-name", built.crate.name, "--output", scratch / "outcome", *files]
    run = builder.run(words, SECONDS, "the interpreter", cwd=RATTLE)
    if run.returncode:
        raise Failure(f"the interpreter ended with {run.returncode}: {shown(run.stderr)}")
    outcome = (scratch / "outcome").read_text().partition("\n")[0]
    if not (outcome.startswith("aborted") if expected.status in (132, 133) else outcome == f"returned {expected.status}"):
        raise Failure(f"the interpreter says {outcome!r}, not status {expected.status}")
    if run.stdout != expected.output:
        raise WrongOutput(f"interpreted, it wrote {shown(run.stdout, 600)!r}, not {shown(expected.output, 600)!r}")


def check_errors(builder, test, expected):
    """The script of errors_test in tests/defs.bzl."""
    given, package = test.attributes, test.label[2:].partition(":")[0]
    source, const_eval = path_of(absolute(given["src"], package)), given.get("const_eval", True)
    deps = [builder.crate(absolute(it, package)) for it in given.get("deps", [])]
    words = [*(["object", "--baseline"] if const_eval else ["interface"]), "--crate-name", "app", "--output", "/dev/null"]
    words += [] if deps else ["--library-crates", "app"]
    for dep in deps:
        words += ["--interface", f"{dep.stem}.rti"]
    for dep in deps if const_eval else []:
        words += ["--codegen-interface", f"{dep.stem}.rtc"]
    run = builder.run([builder.compiler, *words, source.name], SECONDS, "the compiler", cwd=source.parent)
    if run.returncode != expected.status:
        raise Failure(f"the compiler ended with {run.returncode}, not {expected.status}: {shown(run.stderr)}")
    if run.stderr != expected.output:
        raise WrongOutput(f"the compiler wrote {shown(run.stderr)!r}, not {shown(expected.output)!r}")


def has_message(errors, text):
    """Whether the panic's message has the text, as in bazel/run_tests.sh."""
    if not text:
        return True
    starts = list(re.finditer(rb"(?:^|\n)panicked(?:: | at [^\n]*:\n)", errors)) or list(re.finditer(rb"panicked(?:: | at [^\n]*:\n)", errors))[:1]
    return bool(starts) and text in errors[starts[-1].end():]


def check_unit_tests(builder, test, scratch):
    """The script bazel/run_tests.sh, with the harnesses of rattle_test in bazel/rules.bzl."""
    given, package = test.attributes, test.label[2:].partition(":")[0]
    tested = builder.crate(absolute(given["crate"], package), is_tested=True)
    std = builder.crate("//library/std:std")
    core = builder.crate("//library/core:core")
    listed = builder.source_step(tested, "test-list", ".test-list").read_text().splitlines()
    if not listed:
        raise Failure("there are no tests")
    rest = {key: it for key, it in given.items() if key not in ("name", "crate", "args", "flaky", "size", "timeout")}
    executables = []
    for kind, root in (("harness", "plain.rt"), ("io_harness", "with_io.rt")):
        name = re.sub(r"\W", "_", given["name"]) + "_" + kind
        harness = Crate(f"//{package}:{name}", f"//bazel/harness:{root}", True, rest | {"name": name})
        built = builder.make(harness, list({id(it): it for it in (core, tested, std)}.values()), lists_tests=True)
        executables.append(builder.program(built, level_words(rest)))
    reasons = {50: "didn't panic", 51: "returned an error", 132: "panicked", 133: "ran out of room"}
    failed, passed = [], 0
    seconds = int((given.get("args") or [SECONDS])[0])
    for line in listed:
        ident, name, expected, text = (line.split(" ", 3) + ["", "", ""])[:4]
        if expected == "ignored":
            continue
        for executable in executables:
            try:
                run = run_limited([str(executable), ident], seconds, cwd=scratch)
            except subprocess.TimeoutExpired:
                failed.append(f"{name}: timed out")
                break
            status = run.returncode if run.returncode >= 0 else 128 - run.returncode
            if status == 52:
                continue
            if expected == "panics" and status == 132:
                if not has_message(run.stderr, bytes.fromhex(text)):
                    failed.append(f"{name}: panicked without the expected message: {shown(run.stderr, 300)}")
            elif expected or status != 50:
                failed.append(f"{name}: {reasons.get(status, f'status {status}')} {shown(run.stderr, 300)}")
            break
        else:
            failed.append(f"{name}: neither harness has it")
        passed += 1
    if failed:
        raise Failure(f"{len(failed)} of {passed} tests failed\n  " + "\n  ".join(failed))
    return f"{passed} tests"


def official_levels(given):
    """The options for each executable that Bazel builds of a program_test, by what follows its name."""
    levels = {"": level_words(given)}
    if not given.get("o3") and not given.get("baseline"):
        levels[".baseline"] = ["--baseline"]
    if given.get("optimize_too"):
        levels.update({".o3": ["-O3", "--whole-program", "--no-fallback"], ".o3_crates": ["-O3", "--no-fallback"]})
    return levels


def is_interpreted(given):
    return given.get("interpret", True) and not given.get("input")


def official_names(test):
    """The tests that Bazel has for it."""
    if test.kind != "program_test":
        return [test.label]
    names = [f"{test.label}{suffix}_test" for suffix in official_levels(test.attributes)]
    return names + ([f"{test.label}_interpreter_test"] if is_interpreted(test.attributes) else [])


def why_unnamed(given):
    """Why Bazel runs a program only if someone names it, if so."""
    if given.get("loopback"):
        return "it needs a network of its own, so Bazel runs it only when it is named"
    if given.get("processor"):
        return f"it needs an x86-64 processor with {given['processor']}, so Bazel runs it only when it is named"
    return "it is manual, so Bazel runs it only when it is named" if "manual" in given.get("tags", []) else None


def checks_of(builder, test):
    """What is checked for a test."""
    given, label, is_native = test.attributes, test.label, builder.backend == "arm64"
    if test.kind == "errors_test":
        expected = Expected(1, path_of(absolute(given["expected"], label[2:].partition(":")[0])).read_bytes())
        return [Check(label, test, lambda scratch, expected: check_errors(builder, test, expected), expected)]
    if test.kind == "rattle_test":
        def run_units(scratch, expected):
            if is_native:
                raise Deferred("unit.ts")
            return check_unit_tests(builder, test, scratch)
        return [Check(label, test, run_units)]
    if test.kind != "program_test":
        return [Check(label, test, None)]

    def check(name, make):
        def run(scratch, expected):
            reason = why_unnamed(given)
            if reason:
                raise Unsupported(reason)
            run_program(builder, make(), test, scratch, expected)
            missing = [f"{it} = {given[it]}" for it in SIZES if is_native and given.get(it)]
            return f"built without {', '.join(missing)}, for which vrc has no option" if missing else None
        return Check(name, test, run, expected_of(builder, test))

    if is_native:
        found = [check(f"{label}.{level.lower()}", lambda level=level: builder.native_program(label, level)) for level in ("O1", "O3")]
    else:
        found = [check(f"{label}{suffix}_test", lambda level=level: builder.program(builder.crate(label), level))
                 for suffix, level in official_levels(given).items()]
    if is_interpreted(given):
        found.append(Check(f"{label}_interpreter_test", test, lambda scratch, expected: check_interpreter(builder, builder.crate(label), scratch, expected),
                           expected_of(builder, test)))
    return found


def planted(checks, count):
    """Checks with a wrong expectation: in some one character of the output is changed, in some its end is missing or all of it, and in
    some the status is another. They pass if that is noticed, and nothing else is wrong."""
    def spread(all):
        return all[::max(1, len(all) // count)][:count]

    def check(it, what, wrong, is_noticed):
        def run(scratch, expected):
            for folder in ("right", "wrong"):
                (scratch / folder).mkdir()
            it.run(scratch / "right", it.expected)
            try:
                it.run(scratch / "wrong", expected)
            except Failure as failure:
                if is_noticed(failure):
                    return shown(str(failure).encode(), 300)
                raise
            raise Failure(f"nobody noticed {what}")
        return Check(f"{it.name} with {what}", it.test, run, wrong)

    def other_character(output):
        middle = len(output) // 2
        return output[:middle] + bytes([output[middle] ^ 1]) + output[middle + 1:]

    def is_run(test):
        """Whether the test is run with either backend. A program has to say itself that a crate below it calls foreign code."""
        given = test.attributes
        needs = given.get("input"), given.get("cc_deps"), given.get("rust_deps"), why_unnamed(given)
        return all(it is None for it in needs)

    known = [it for it in checks if it.expected and is_run(it.test)]
    is_output = lambda error: isinstance(error, WrongOutput)
    is_status = lambda error: "not 77" in str(error) or "not status 77" in str(error)
    found = []
    for it in spread([it for it in known if it.expected.output]):
        status, output = it.expected.status, it.expected.output
        for what, wrong in (("another character", other_character(output)), ("a missing end", output[:-1]), ("no output", b"")):
            found.append(check(it, what, Expected(status, wrong), is_output))
    # No test expects this status, and the interpreter tells it from an abort.
    return found + [check(it, "another status", Expected(77, it.expected.output), is_status) for it in spread(known)]


def packages_of(pattern):
    folder = pattern.removesuffix("...").strip("/")
    if not pattern.endswith("..."):
        return [folder]
    # The folders of the tree may be links, which rglob doesn't follow.
    tops = [RATTLE / folder] if folder else [it for it in RATTLE.iterdir() if it.is_dir() and it.name != "build"]
    found = {it.parent.relative_to(RATTLE).as_posix() for top in tops for it in top.rglob("BUILD.bazel")}
    return sorted(found if folder else found | {""})


def read_tests(graph):
    """Reads all of the tree, and gives its tests."""
    for package in packages_of("..."):
        graph.read(package)
    tests = [graph.tests[label] for package in graph.packages.values() for label in package]
    unknown = {it.kind for it in tests} - {"program_test", "errors_test", "rattle_test", *NOT_RUN}
    if unknown:
        sys.exit(f"nothing here says why these rules aren't run: {', '.join(sorted(unknown))}")
    return tests


def read_twins(graph):
    """Reads our own programs, which run.ts has linked into the tree, and gives their tests."""
    graph.read(TWIN_PACKAGE)
    return [graph.tests[label] for label in graph.packages[TWIN_PACKAGE]]


def read_exceptions(file, twins):
    """Reads which tests can't pass on macOS, and gives why by the patterns of their names. Ends this if the file is wrong: each entry
    needs a kind and a reason, and also a twin or a reason why there is none if it is of a kind that has them."""
    found, used, problems = {}, set(), []
    labels = {it.label for it in twins}
    for entry in json.loads(file.read_text()):
        pattern, kind = entry.get("tests"), entry.get("kind")
        texts = {it: entry[it] for it in ("tests", "kind", "reason", "says", "notRun", "twin", "noTwin") if it in entry}
        if len(texts) != len(entry) or not all(isinstance(it, str) and it for it in texts.values()) or not pattern or not entry.get("reason"):
            problems.append(f"{pattern} needs \"tests\", \"kind\" and \"reason\", and may have \"says\" or \"notRun\", and \"twin\" or \"noTwin\". All are texts")
            continue
        if "says" in entry and "notRun" in entry:
            problems.append(f"{pattern} can't say anything if it isn't run")
        if pattern in found:
            problems.append(f"{pattern} is there twice")
        if kind not in KINDS:
            problems.append(f"{pattern} has the kind {kind}, which is none of {', '.join(KINDS)}")
        if (("twin" in entry) + ("noTwin" in entry)) != (kind in TWINNED):
            problems.append(f"{pattern} is {kind}, and " + ("needs either a twin or the reason why it has none" if kind in TWINNED else "has no twin"))
        if "twin" in entry and entry["twin"] not in labels:
            problems.append(f"{pattern} has the twin {entry['twin']}, and {TWIN_PACKAGE} has no such program")
        used.add(entry.get("twin"))
        found[pattern] = Known(f"{kind}, {entry['reason']}", kind, entry.get("says"), entry.get("notRun"))
    problems += [f"{it} is the twin of no test" for it in sorted(labels - used)]
    if problems:
        sys.exit(f"{file} is wrong:\n  " + "\n  ".join(problems))
    return found


def is_named(label, pattern):
    package, _, name = pattern.removeprefix("//").partition(":")
    own, _, own_name = label[2:].partition(":")
    is_below = own.startswith(package.removesuffix("...")) or own == package.removesuffix("/...") if package.endswith("...") else own == package
    return is_below and (not name or fnmatch.fnmatchcase(own_name, name))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tree", type=Path, required=True, help="the folder that has the official rattle/")
    parser.add_argument("--list", action="store_true", help="only print each test that Bazel has: its name, its rule, why it isn't run and what declares it, with tabs between them")
    parser.add_argument("--backend", choices=["arm64", "x86"], default="arm64")
    parser.add_argument("--compiler", type=Path)
    parser.add_argument("--cache", type=Path, help="the folder for what is built")
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--threads", type=int, default=1, help="for each step of the compiler")
    parser.add_argument("--seconds", type=int, default=BUILD_SECONDS, help="for each step of the compiler")
    parser.add_argument("--guard", action="append", default=[], help="a program that starts each program that is tested")
    parser.add_argument("--address-space", type=int, default=0, help="the KiB of addresses that a program of macOS has before it asks for any")
    parser.add_argument("--exceptions", type=Path, help="JSON with the tests that can't pass on macOS, as judge/suite/README.md describes it. Our own programs are only run with this")
    parser.add_argument("--only-exceptions", action="store_true", help="only those tests, and our own programs")
    parser.add_argument("--failures", type=Path, help="JSON that maps patterns of names to the defect because of which those fail and to what they say")
    parser.add_argument("--report", type=Path, help="write every result here, as JSON")
    parser.add_argument("--kind", action="append", help="only tests of this rule, like program_test")
    parser.add_argument("--shard", default="0/1", help="only one part of the tests, like 0/4")
    parser.add_argument("--planted", type=int, help="see whether as many wrong expected outputs are noticed, and as many wrong statuses")
    parser.add_argument("tests", nargs="*", default=["..."], help="a PACKAGE, a PACKAGE:NAME, where NAME may have a *, or a PACKAGE/...")
    args = parser.parse_args()

    use_tree(args.tree)
    if args.list:
        for test in read_tests(Graph()):
            for name in official_names(test):
                print(name, test.kind, NOT_RUN.get(test.kind, ""), test.label, sep="\t")
        return
    if args.compiler is None or args.cache is None:
        parser.error("--compiler and --cache are needed")

    builder = Builder(args.backend, args.compiler.resolve(), args.cache.resolve(), args.threads, args.seconds, args.guard, args.address_space)
    every = read_tests(builder.graph)
    twins = read_twins(builder.graph) if args.exceptions else []
    exceptions = read_exceptions(args.exceptions, twins) if args.exceptions else {}
    failures = {it: Known(**known) for it, known in json.loads(args.failures.read_text()).items()} if args.failures else {}
    names = {check.name: test for test in every for check in checks_of(builder, test)}
    matches = {it: fnmatch.filter(names, it) for it in (*exceptions, *failures)}
    unmatched = [it for it, own in matches.items() if not own]
    if unmatched:
        sys.exit(f"no test has these names, which {args.exceptions} or {args.failures} has: {', '.join(unmatched)}")
    twice = [name for name in names if sum(name in own for own in matches.values()) > 1]
    if twice:
        sys.exit(f"more than one pattern of {args.exceptions} and {args.failures} has these: {', '.join(twice)}")
    known = {name: (exceptions | failures)[pattern] for pattern, own in matches.items() for name in own}
    for name, why in known.items():
        for is_so, allowed, reason in ((why.kind == "types-at-run-time", MAKE_TYPES, "it makes types as it runs"), (why.not_run, BY_CHANCE, "it ends by chance")):
            if is_so and names[name].label not in allowed:
                sys.exit(f"{args.exceptions}: {name} is no test that may be left out since {reason}. That needs a review")

    every = every + twins
    if args.only_exceptions:
        labels = {names[name].label for it in exceptions for name in matches[it]}
        every = [it for it in every if it.label in labels] + twins
    chosen = [it for it in every if any(is_named(it.label, pattern) for pattern in args.tests)]
    chosen = [it for it in chosen if not args.kind or it.kind in args.kind]
    part, parts = map(int, args.shard.split("/"))
    tests = chosen[part::parts]
    checks = [check for test in tests for check in checks_of(builder, test)]
    if args.planted:
        # Of one that fails anyway nobody can say whether a change was noticed.
        checks = planted([it for it in checks if it.name not in known], args.planted)
    if not checks:
        sys.exit("there are no tests")
    print(f"{len(checks)} checks of {len(tests)} tests, {args.jobs} at a time", flush=True)

    def run(check):
        start = time.monotonic()
        why = known.get(check.name)
        is_unrun = check.run is None or any(fnmatch.fnmatchcase(check.name, it) for it in UNRUN[args.backend])
        try:
            if check.run is None:
                raise Unsupported(NOT_RUN[check.test.kind])
            if why and why.not_run:
                raise Unsupported(why.not_run)
            with tempfile.TemporaryDirectory(prefix="rattle-check-") as scratch:
                note = check.run(Path(scratch).resolve(), check.expected) or ""
            result = "stale" if why or is_unrun else "ok"
        except Deferred as other:
            result, note = "deferred", str(other)
        except Unsupported as error:
            if why and why.says is None:
                result, note = "excepted", f"{why.reason}: {error}"
            else:
                result, note = ("not-run", str(error)) if is_unrun else ("FAILED", f"nobody knows that it isn't run: {error}")
        except Failure as error:
            # Another failure of the same test is not the known one.
            is_known = why is not None and why.says is not None and why.says in str(error)
            result, note = ("excepted", f"{why.reason}: {error}") if is_known else ("FAILED", str(error))
        except Exception:
            # This script is wrong. All else is still checked.
            result, note = "FAILED", traceback.format_exc()
        seconds = time.monotonic() - start
        if result in ("FAILED", "stale"):
            print(f"{result:8} {check.name} ({seconds:.1f}s): {note}", flush=True)
        return {"name": check.name, "test": check.test.label, "rule": check.test.kind, "result": result, "note": note, "seconds": round(seconds, 2)}

    results = []
    with ThreadPoolExecutor(args.jobs) as pool:
        for result in pool.map(run, checks):
            results.append(result)
            # A run that is stopped leaves what it found until then. Its number of checks tells that there were more.
            if args.report and (len(results) % 50 == 0 or len(results) == len(checks)):
                args.report.write_text(json.dumps({"checks": len(checks), "results": results}, indent=1) + "\n")
    counts, others = {}, {}
    for it in results:
        counts[it["result"]] = counts.get(it["result"], 0) + 1
        if it["result"] == "not-run":
            others.setdefault((it["rule"], it["note"]), []).append(it["name"])
    for (rule, note), names in sorted(others.items(), key=lambda it: (it[0][0], -len(it[1]))):
        print(f"not run  {len(names)} of {rule}: {note} (as {names[0]})")
    print(", ".join(f"{count} {result}" for result, count in sorted(counts.items())))
    sys.exit(WRONG if counts.get("FAILED") or counts.get("stale") else 0)


if __name__ == "__main__":
    main()
