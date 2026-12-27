/* Tests of what runs the official tests: the script that reads them, the program that starts them, and what is made of the results.
 * These need no compiler. */
import assert from 'node:assert/strict';
import { type SpawnSyncReturns, spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { text } from 'node:stream/consumers';
import { after, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { runText } from '../../chain/lib/run.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { type Checked, compileProgram, describeExceptions, expectedChecks, judge, readFailures, readReport, requireAll } from '../suite/run.ts';

const SUITE = join(REPOSITORY, 'judge/suite');

const work = mkdtempSync(join(tmpdir(), 'vega-suite-test-'));
after(() => rmSync(work, { recursive: true }));

/** Writes files to a new folder, and gives its path. */
function write(name: string, files: Readonly<Record<string, string>>): string {
  const folder = join(work, name);
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
  }
  return folder;
}

/** Runs Python with the script, whose official folder is this one. */
function python(rattle: string, code: string): SpawnSyncReturns<string> {
  const start = `import sys\nfrom pathlib import Path\nsys.path.insert(0, ${JSON.stringify(SUITE)})\nimport check_programs as suite\nsuite.RATTLE = Path(${JSON.stringify(rattle)}).resolve()\n`;
  return spawnSync('/usr/bin/python3', ['-I', '-B', '-c', start + code], { encoding: 'utf8' });
}

function runPython(rattle: string, code: string): string {
  const { status, stdout, stderr } = python(rattle, code);
  assert.equal(status, 0, stderr);
  return stdout;
}

test('a folder has the id that git gives it, and the script refuses all others', () => {
  const tree = write('tree', { 'rattle/a.b/file': 'one\n', 'rattle/a/file': 'two\n', 'rattle/a/run.sh': 'three\n', 'rattle/z': '' });
  const rattle = join(tree, 'rattle');
  chmodSync(join(rattle, 'a/run.sh'), 0o755);
  symlinkSync('file', join(rattle, 'a/link'));
  const git = (...args: string[]): string => runText('git', ['-C', rattle, '-c', 'core.fileMode=true', '-c', 'core.autocrlf=false', ...args]).trim();
  git('init', '--quiet');
  git('add', '.');
  const id = git('write-tree');
  rmSync(join(rattle, '.git'), { recursive: true });
  assert.equal(runPython(rattle, 'print(suite.tree_id(suite.RATTLE, is_top=True).hex())').trim(), id);

  // The judge gives it a folder of links, and what the bootstrap generates beside them.
  const links = join(work, 'links/rattle');
  mkdirSync(join(links, 'build'), { recursive: true });
  writeFileSync(join(links, 'build/generated'), '');
  for (const name of ['a', 'a.b', 'z']) symlinkSync(join(rattle, name), join(links, name));
  assert.equal(runPython(links, 'print(suite.tree_id(suite.RATTLE, is_top=True).hex())').trim(), id);

  const { status, stderr } = spawnSync('/usr/bin/python3', ['-I', '-B', join(SUITE, 'check_programs.py'), '--tree', tree, '--list'], { encoding: 'utf8' });
  assert.equal(status, 1);
  assert.match(stderr, new RegExp(`is not the pinned official source: git calls it ${id}`));
});

/** A build file with each kind of test that is read in a way of its own. */
const BUILD = `
load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("//bazel:antt.bzl", "antt_library")
load("//compiler/typeck/tests:defs.bzl", other_test = "program_test")
load("//tests:defs.bzl", "SIZE", "errors_test", "program_test", "theorem_test")

cc_library(name = "native", srcs = ["native.c"])
program_test(name = "plain", status = 3, stack_size = SIZE)
[program_test(name = "fast" + str(it), optimize_too = True, input = "in", cc_deps = [":native"]) for it in range(2)]
errors_test(name = "wrong", src = "wrong.rt", expected = "wrong.txt")
antt_library(name = "logic")
other_test(name = "cases_test", program = ":plain")
theorem_test(name = "proof", crate = ":plain")
`;

test('the tests of a build file have the names that Bazel gives them, and a rule of the same name in another file is another rule', () => {
  const rattle = write('names/rattle', { 'BUILD.bazel': '', 'tests/defs.bzl': 'SIZE = 1 << 20\n', 'one/BUILD.bazel': BUILD, 'one/wrong.txt': 'error\n' });
  const code = 'for test in suite.read_tests(suite.Graph()):\n  print(test.kind, *suite.official_names(test), test.attributes.get("stack_size", ""))';
  assert.deepEqual(runPython(rattle, code).trimEnd().split('\n').map((line) => line.trimEnd()), [
    'program_test //one:plain_test //one:plain.baseline_test //one:plain_interpreter_test 1048576',
    ...[0, 1].map((it) => `program_test ${['', '.baseline', '.o3', '.o3_crates'].map((level) => `//one:fast${it}${level}_test`).join(' ')}`),
    'errors_test //one:wrong',
    'antt_library //one:logic_test',
    'program_test of //compiler/typeck/tests:defs.bzl //one:cases_test',
    'theorem_test //one:proof',
  ]);
});

test('a rule of tests that nobody has heard of is an error', () => {
  const rattle = write('unknown/rattle', { 'BUILD.bazel': '', 'one/BUILD.bazel': 'strange_test(name = "it")\nfilegroup(name = "files")\n' });
  const { status, stderr } = python(rattle, 'suite.read_tests(suite.Graph())');
  assert.equal(status, 1);
  assert.match(stderr, /nothing here says why these rules aren't run: strange_test/);
});

/** Checks of a program that writes `right` and ends with 0, by judges that look at some of that. */
const CHECKS = `
test = suite.Test("//one:it", "program_test", {})
def judge(name, is_right):
    def run(scratch, expected):
        if name == "never": raise suite.Failure("it never runs")
        if name != "nothing" and expected.status != 0: raise suite.Failure(f"exited with 0, not {expected.status}")
        if not is_right(expected.output): raise suite.WrongOutput("wrote another")
    return suite.Check(name, test, run, suite.Expected(0, b"right"))
import tempfile
judges = {"all": lambda it: it == b"right", "nothing": lambda it: True, "start": lambda it: b"right".startswith(it), "never": None}
for name, is_right in judges.items():
    for check in suite.planted([judge(name, is_right)], 20):
        with tempfile.TemporaryDirectory() as scratch:
            try:
                check.run(Path(scratch), check.expected)
                print(check.name, "| noticed")
            except suite.Failure as failure:
                print(check.name, "|", failure)
`;

test('a judge that does not look at the output or the status is found, and one that always fails too', () => {
  const kinds = ['another character', 'a missing end', 'no output', 'another status'];
  const say = (judge: string, said: (kind: string) => string): string[] => kinds.map((kind) => `${judge} with ${kind} | ${said(kind)}`);
  assert.deepEqual(runPython(work, CHECKS).trimEnd().split('\n'), [
    ...say('all', () => 'noticed'),
    ...say('nothing', (kind) => `nobody noticed ${kind}`),
    ...say('start', (kind) => (kind === 'a missing end' || kind === 'no output' ? `nobody noticed ${kind}` : 'noticed')),
    ...say('never', () => 'it never runs'),
  ]);
});

test('a program is built at both levels, and what is missing in one that passes is told', () => {
  const rattle = write('levels/rattle', { 'BUILD.bazel': '', 'tests/defs.bzl': 'SIZE = 1 << 20\n', 'one/BUILD.bazel': BUILD, 'one/wrong.txt': 'error\n' });
  const code = `
builder = suite.Builder("arm64", Path("/usr/bin/true"), None, 1)
tests = {it.label: it for it in suite.read_tests(builder.graph)}
builder.native_program = lambda label, level: print("built", label, level)
suite.run_program = lambda *_: None
for label in ("//one:plain", "//one:fast0"):
    for check in suite.checks_of(builder, tests[label]):
        print(check.name, check.expected.status)
        if ".o" in check.name: print(check.run(None, check.expected))
`;
  assert.deepEqual(runPython(rattle, code).trimEnd().split('\n'), [
    ...['1', '3'].flatMap((level) => [`//one:plain.o${level} 3`, `built //one:plain O${level}`, 'built without stack_size = 1048576, for which vrc has no option']),
    '//one:plain_interpreter_test 3',
    ...['1', '3'].flatMap((level) => [`//one:fast0.o${level} 0`, `built //one:fast0 O${level}`, 'None']),
  ]);
});

/** What a run of the script gives: its status, what it says of its own, and what became of each test. */
interface Outcome {
  readonly status: number | null;
  readonly stderr: string;
  readonly results: Readonly<Record<string, string>>;
}

/** Runs the script on a tree of its own, without the check whether that is the pinned one. */
function runScript(rattle: string, failures: object, exceptions: readonly object[] = [], ...options: readonly string[]): Outcome {
  const [report, known, list] = [join(work, 'report.json'), join(work, 'known.json'), join(work, 'exceptions.json')];
  rmSync(report, { force: true });
  writeFileSync(known, JSON.stringify(failures));
  writeFileSync(list, JSON.stringify(exceptions));
  const words = ['', '--tree', dirname(rattle), '--backend', 'arm64', '--compiler', '/usr/bin/true', '--cache', work, '--report', report, '--failures', known, '--exceptions', list, ...options];
  const code = `
suite.use_tree = lambda tree: None
suite.UNRUN = {"arm64": ("//one:unrun*", "//one:runs*")}
suite.BY_CHANCE = ("//one:left_out",)
def build(self, label, level):
    if "unrun" in label or "unknown" in label: raise suite.Unsupported("it can't be")
    return label
def run(builder, label, *_):
    if "bad" in label: raise suite.Failure("exited with 1")
    if "broken" in label: raise KeyError(label)
suite.Builder.native_program, suite.run_program = build, run
suite.check_interpreter = lambda *_: None
suite.Builder.crate = lambda self, label: label
sys.argv = ${JSON.stringify(words)}
suite.main()
`;
  const { status, stderr } = python(rattle, code);
  return { status, stderr, results: existsSync(report) ? Object.fromEntries(readReport(status, report).map(({ name, result }) => [name, result])) : {} };
}

/** A tree whose package `one` has programs with these names, and whose package of our own has one with each of the others. */
function programs(folder: string, names: readonly string[], twins: readonly string[] = []): string {
  const declare = (all: readonly string[]): string => `load("//tests:defs.bzl", "program_test")\n${all.map((name) => `program_test(name = "${name}", interpret = False)\n`).join('')}`;
  return write(`${folder}/rattle`, { 'BUILD.bazel': '', 'one/BUILD.bazel': declare(names), 'build/twins/BUILD.bazel': declare(twins) });
}

/** What becomes of both checks of each program. */
const bothLevels = (ends: Readonly<Record<string, string>>): Record<string, string> => Object.fromEntries(Object.entries(ends).flatMap(([label, end]) => [[`${label}.o1`, end], [`${label}.o3`, end]]));

test('each way in which a check can end is told apart', () => {
  const rattle = programs('ends', ['good', 'bad', 'bad_known', 'bad_other', 'known', 'broken', 'unrun', 'unknown', 'runs']);
  const known = (says: string): object => ({ reason: 'defect 1', says });
  const { status, results } = runScript(rattle, { '//one:bad_known.*': known('exited with 1'), '//one:bad_other.*': known('exited with 2'), '//one:known.*': known('exited') });
  const ends = { good: 'ok', bad: 'FAILED', bad_known: 'excepted', bad_other: 'FAILED', known: 'stale', broken: 'FAILED', unrun: 'not-run', unknown: 'FAILED', runs: 'stale' };
  assert.deepEqual(results, bothLevels(Object.fromEntries(Object.entries(ends).map(([name, end]) => [`//one:${name}`, end]))));
  assert.equal(status, 3);
});

const TWIN = '//build/twins:it';

test('a test that cannot pass on macOS has to fail as the list says, or not to be run at all', () => {
  const rattle = programs('exceptions', ['bad', 'bad_other', 'good', 'unknown', 'runs_now', 'left_out', 'plain'], ['it']);
  const linux = { kind: 'linux-only-call', reason: 'macOS has no such call' };
  const exceptions = [
    { tests: '//one:bad.o?', ...linux, says: 'exited with 1', twin: TWIN },
    { tests: '//one:bad_other.o?', ...linux, says: 'exited with 2', noTwin: 'there is nothing to check' },
    { tests: '//one:good.o?', ...linux, says: 'exited', twin: TWIN },
    { tests: '//one:unknown.o?', kind: 'bazel-only', reason: 'Bazel makes its input' },
    { tests: '//one:runs_now.o?', kind: 'x86-assembly-or-elf', reason: 'it has assembly' },
    { tests: '//one:left_out.o?', kind: 'macos-cannot', reason: 'its end depends on chance', notRun: 'one of ten fails', twin: TWIN },
  ];
  const excepted = { '//one:bad': 'excepted', '//one:bad_other': 'FAILED', '//one:good': 'stale', '//one:unknown': 'excepted', '//one:runs_now': 'stale', '//one:left_out': 'excepted' };
  const { status, results } = runScript(rattle, {}, exceptions);
  assert.deepEqual(results, bothLevels({ ...excepted, '//one:plain': 'ok', [TWIN]: 'ok' }));
  assert.equal(status, 3);
  assert.deepEqual(runScript(rattle, {}, exceptions, '--only-exceptions').results, bothLevels({ ...excepted, [TWIN]: 'ok' }));
});

test('a list of exceptions with a mistake runs nothing', () => {
  const rattle = programs('mistakes', ['bad', 'other'], ['it']);
  const right = { tests: '//one:bad.o?', kind: 'macos-cannot', reason: 'macOS has no such limit', says: 'exited', twin: TWIN };
  const { twin, ...alone } = right;
  assert.equal(runScript(rattle, {}, [right]).results['//one:bad.o1'], 'excepted');
  const mistakes: readonly (readonly [readonly object[], RegExp])[] = [
    [[{ ...right, tests: '//one:none.o?' }], /no test has these names, .*: \/\/one:none\.o\?/],
    [[right, { ...right, tests: '//one:*.o1' }], /more than one pattern .* has these: \/\/one:bad\.o1/],
    [[right, right], /is there twice/],
    [[{ ...right, kind: 'too-hard' }], /has the kind too-hard, which is none of macos-cannot, /],
    [[{ ...right, reason: '' }], /needs "tests", "kind" and "reason"/],
    [[{ ...right, why: 'a' }], /needs "tests", "kind" and "reason"/],
    [[{ ...right, notRun: 'a' }], /can't say anything if it isn't run/],
    [[alone, { ...right, tests: '//one:other.o?' }], /bad\.o\? is macos-cannot, and needs either a twin or the reason why it has none/],
    [[{ ...right, noTwin: 'a' }], /needs either a twin or the reason why it has none/],
    [[right, { ...right, tests: '//one:other.o?', kind: 'bazel-only' }], /other\.o\? is bazel-only, and has no twin/],
    [[{ ...right, twin: '//build/twins:other' }], /has the twin \/\/build\/twins:other, and build\/twins has no such program/],
    [[{ ...alone, noTwin: 'a' }], new RegExp(`${twin} is the twin of no test`)],
    // Only the tests of MAKE_TYPES may have this kind, at whichever level.
    ...['o?', 'o3'].map((level) => [[right, { ...alone, tests: `//one:other.${level}`, kind: 'types-at-run-time' }], /\/\/one:other\.o\d is no test that may be left out since it makes types .* That needs a review/] as const),
    [[right, { tests: '//one:other.o?', kind: 'bazel-only', reason: 'a', notRun: 'a' }], /\/\/one:other\.o\d is no test that may be left out since it ends by chance/],
  ];
  for (const [exceptions, said] of mistakes) {
    const { status, stderr, results } = runScript(rattle, {}, exceptions);
    assert.deepEqual([status, results], [1, {}]);
    assert.match(stderr, said);
  }
});

test('a file that Bazel makes with the shell is made once for our compiler, and never for the official one', () => {
  const rule = 'genrule(name = "it", outs = ["in", "out"], cmd = "echo run >> $(location in)\\necho $$((1 + 2)) > $(location out)")\n';
  const rattle = write('generated/rattle', { 'one/BUILD.bazel': `${rule}genrule(name = "other", outs = ["list"], cmd = "cp $(SRCS) $(location list)")\n` });
  const cache = join(work, 'generated-cache');
  const code = `
for backend in ("arm64", "x86"):
    builder = suite.Builder(backend, Path("/usr/bin/true"), Path(${JSON.stringify(cache)}), 1)
    builder.graph.read("one")
    for name in ("in", "out", "in", "list"):
        try:
            file = builder.file("//one:" + name)
            print(backend, name, file.read_text().split() if file.exists() else "is missing")
        except suite.Unsupported as error:
            print(backend, name, error)
`;
  assert.deepEqual(runPython(rattle, code).trimEnd().split('\n'), [
    ...["arm64 in ['run']", "arm64 out ['3']", "arm64 in ['run']", 'arm64 list //one:list is generated from what only Bazel knows'],
    ...['in', 'out', 'in', 'list'].map((name) => `x86 ${name} is missing`),
  ]);
});

test('a limit on addresses is told from what macOS has given out before', () => {
  const code = `
for backend in ("arm64", "x86"):
    builder = suite.Builder(backend, Path("/usr/bin/true"), None, 1, address_space=1000000)
    for given in ({}, {"ulimits": ["-s 1024", "-v 300000"]}, {"ulimits": ["-v 300000"], "table_space": 1 << 20}, {"ulimits": ["-s unlimited", "-v 300000"]}):
        print(*suite.limits_of(builder, given), sep=", ")
`;
  // Without the 256 MiB for tables and the stack of the first thread, which only the official compiler's code maps.
  assert.deepEqual(runPython(work, code).trimEnd().split('\n'), [
    ...['-s 8192', '-s 1024, -v 1036832', '-v 1290784', '-s unlimited, -v 1037856'],
    ...['-s 8192', '-s 1024, -v 300000', '-v 300000', '-s unlimited, -v 300000'],
  ]);
});

test('the report on exceptions counts tests by their kind, and names those without a twin and those that pass', () => {
  const checked = (test: string, result: Checked['result']): Checked[] => ['o1', 'o3'].map((level) => ({ name: `${test}.${level}`, test, rule: 'program_test', result, note: '', seconds: 1 }));
  const exceptions = [
    { tests: '//a:b*.o?', kind: 'macos-cannot', reason: 'a' },
    { tests: '//a:c.o?', kind: 'macos-cannot', reason: 'a', noTwin: 'nothing can' },
    { tests: '//a:d.o?', kind: 'bazel-only', reason: 'a' },
  ];
  const results = [...checked('//a:b1', 'excepted'), ...checked('//a:b2', 'excepted'), ...checked('//a:c', 'stale'), ...checked('//a:d', 'excepted'), ...checked(TWIN, 'ok')];
  assert.deepEqual(describeExceptions(exceptions, results).split('\n').map((line) => line.trim()), [
    '3  macos-cannot',
    '1  bazel-only',
    '4  in all',
    '1  programs of our own in their place, of whose 2 checks 2 pass',
    'without a twin: 1',
    '//a:c.o?: nothing can',
    'exceptions that pass: 2',
    '//a:c.o1',
    '//a:c.o3',
  ]);
});

test('a report that is not whole is no report', () => {
  const file = join(work, 'whole.json');
  const result = { name: 'a', test: 'a', rule: 'b', result: 'ok', note: '', seconds: 1 };
  const read = (status: number, checks: number): unknown => {
    writeFileSync(file, JSON.stringify({ checks, results: [result] }));
    return readReport(status, file);
  };
  assert.deepEqual([read(0, 1), read(3, 1)], [[result], [result]]);
  assert.throws(() => read(0, 2), /is no whole report/);
  // Python ends with 1 if the script itself fails.
  assert.throws(() => read(1, 1), /ended with 1, and not all tests were run/);
});

test('the checks of a program are at two levels, whatever its official tests are', () => {
  const declare = (label: string, rule: string, ...endings: readonly string[]): Parameters<typeof expectedChecks>[0] => endings.map((ending) => ({ name: `${label}${ending}`, rule, reason: '', label }));
  const tests = [
    ...declare('//a:b', 'program_test', '_test', '.baseline_test', '.o3_test', '.o3_crates_test', '_interpreter_test'),
    // Two official programs have such a name.
    ...declare('//a:c.o3', 'program_test', '_test'),
    ...declare('//a:d_test', 'errors_test', ''),
    ...declare('//a:e', 'antt_library', '_test'),
  ];
  assert.deepEqual([...expectedChecks(tests)], ['//a:b.o1', '//a:b.o3', '//a:b_interpreter_test', '//a:c.o3.o1', '//a:c.o3.o3', '//a:d_test', '//a:e_test']);
});

const GREEDY = `
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
static void *wait_long(void *it) { sleep(60); return it; }
// This and all below stop far below what the computer has, also if nobody ends it.
static void start_threads(void) {
    for (int i = 0; i < 60; i++) { pthread_t it; if (pthread_create(&it, NULL, wait_long, NULL)) exit(3); }
    sleep(60);
    _exit(0);
}
int main(int count, char **words) {
    (void)count;
    if (!strcmp(words[1], "threads")) start_threads();
    if (!strcmp(words[1], "processes")) for (int i = 0; i < 12; i++) if (!fork()) { sleep(60); _exit(0); }
    // If this were not volatile, clang would leave out memory that nobody reads.
    if (!strcmp(words[1], "bytes")) for (volatile char *start = malloc(64 << 20), *it = start; it < start + (64 << 20); it += 4096) *it = 1;
    // 1 MiB each, and it stops far below what the disk has.
    if (!strcmp(words[1], "written")) for (int i = 0; i < 64; i++) { static char text[1 << 20]; if (write(1, text, sizeof text) < 0) return 3; usleep(1000); }
    if (!strcmp(words[1], "left")) { if (!fork()) { sleep(60); _exit(0); } return 8; }
    // The second one is in a group of its own, and belongs to nobody once the first has ended.
    if (!strcmp(words[1], "apart")) { if (!fork()) { setsid(); if (!fork()) start_threads(); sleep(1); _exit(0); } }
    // This one is only known from the time when its parent was there.
    if (!strcmp(words[1], "orphan") && !fork()) { if (!fork()) { setsid(); while (getppid() != 1) usleep(1000); start_threads(); } usleep(200000); _exit(0); }
    // And this one only from the group, whose first process ends as soon as it has started it.
    if (!strcmp(words[1], "group") && !fork()) { setsid(); usleep(200000); if (!fork()) { while (getppid() != 1) usleep(1000); start_threads(); } _exit(0); }
    if (!strcmp(words[1], "abort")) __builtin_trap();
    if (!strcmp(words[1], "end")) return 7;
    sleep(60);
    return 4;
}
`;

test('a program that takes too much is ended with all that it has started, and others end as they do', async () => {
  const [guard, greedy, source] = [join(work, 'guard'), join(work, 'greedy'), join(work, 'greedy.c')];
  writeFileSync(source, GREEDY);
  compileProgram(join(SUITE, 'guard.c'), guard);
  compileProgram(source, greedy);
  const start = async (...words: readonly string[]): Promise<{ readonly status: unknown; readonly stderr: string }> => {
    // It is the first process of its group only then.
    const child = spawn(guard, words, { stdio: ['ignore', 'ignore', 'pipe'], detached: true });
    const said = text(child.stderr);
    const [status]: unknown[] = await once(child, 'close');
    return { status, stderr: await said };
  };
  const runGreedy = (what: string): ReturnType<typeof start> => start('20', '8', '32', '16', '/bin/sh', '-c', `'${greedy}' ${what} > '${join(work, 'written')}' 2> /dev/null\nexit $?`);
  const isLeft = (): boolean => spawnSync('/usr/bin/pgrep', ['-f', greedy]).status === 0;

  assert.equal((await runGreedy('end')).status, 7);
  // Each run of the judge compiles it anew.
  compileProgram(join(SUITE, 'guard.c'), guard);
  assert.equal((await runGreedy('end')).status, 7);
  // macOS kills whoever asks to control a crashed program of its own, and this is one.
  assert.deepEqual(await start('20', '8', '32', '16', '/usr/bin/true'), { status: 0, stderr: '' });
  // As a shell tells of SIGTRAP.
  assert.equal((await runGreedy('abort')).status, 133);
  for (const [what, most] of [['threads', 20], ['processes', 8], ['bytes', 32 << 20], ['written', 16 << 20]] as const) {
    const { status, stderr } = await runGreedy(what);
    assert.match(stderr, new RegExp(`^guard: ended for its (bytes )?${what}, since it had \\d+ and may have ${most}\n$`));
    assert.equal(status, 125);
    assert.ok(!isLeft(), what);
  }
  assert.equal((await runGreedy('left')).status, 8);
  assert.ok(!isLeft());
  for (const what of ['apart', 'orphan', 'group']) {
    assert.match((await runGreedy(what)).stderr, /^guard: ended for its threads, since it had \d+ and may have 20\n$/, what);
    assert.ok(!isLeft(), what);
  }

  assert.match((await start('0', '8', '32', '16', '/usr/bin/true')).stderr, /`0` is no limit/);
  assert.match(spawnSync(guard, ['9', '9', '9', '9', '/usr/bin/true'], { encoding: 'utf8' }).stderr, /it has to be the first process of its group/);

  // Whoever has started the guard may be killed, and then nobody applies a limit of time.
  const starter = spawn('/usr/bin/python3', ['-I', '-c', `import subprocess; subprocess.Popen(${JSON.stringify([guard, '20', '8', '32', '16', greedy, 'wait'])}, start_new_session=True).wait()`], { stdio: 'ignore' });
  const waitUntil = async (isDone: () => boolean): Promise<void> => {
    for (const end = performance.now() + 20_000; !isDone(); await sleep(20)) assert.ok(performance.now() < end);
  };
  await waitUntil(isLeft);
  starter.kill('SIGKILL');
  await waitUntil(() => !isLeft());

  // Whoever has started it may also ask it to end the test.
  const asked = spawn(guard, ['20', '8', '32', '16', greedy, 'wait'], { stdio: 'ignore', detached: true });
  const end = once(asked, 'close');
  await waitUntil(isLeft);
  asked.kill('SIGTERM');
  assert.deepEqual(await end, [125, null]);
  assert.ok(!isLeft());
});

test('the names of all tests have to be those that Bazel has', () => {
  const bazel = { tests: 2, sha256: sha256('//a:b\n//a_b:c\n') };
  requireAll(['//a_b:c', '//a:b'], bazel);
  for (const names of [['//a:b'], ['//a:b', '//a_b:d'], ['//a:b', '//a:b', '//a_b:c']]) assert.throws(() => requireAll(names, bazel), /they are not the 2 that Bazel has/);
});

test('a failure is known only by a defect that is open', () => {
  const defect = { seed: null, program: 'a.rt', rootCause: null, class: null, component: 'a.rs', foundBy: 'suite', fix: null, test: null, severity: 2, state: 'open' };
  const closed = { ...defect, rootCause: 'a', class: 'b', test: 'c', state: 'closed' };
  const repository = write('ledger', { 'judge/ledger/1.json': JSON.stringify(defect), 'judge/ledger/2.json': JSON.stringify(closed) });
  const file = join(work, 'failures.json');
  const read = (known: unknown): unknown => {
    writeFileSync(file, JSON.stringify({ '//a:b.o*': known }));
    return readFailures(file, repository);
  };
  assert.deepEqual(read({ defect: 1, says: 'exited' }), { '//a:b.o*': { reason: 'defect 1', says: 'exited' } });
  for (const defect of [2, 3, '1', null]) assert.throws(() => read({ defect, says: 'exited' }), /is not open in the ledger/);
  assert.throws(() => read(1), /is not open in the ledger/);
  for (const says of ['', 1, undefined]) assert.throws(() => read({ defect: 1, says }), /needs a text in "says"/);
});

test('a failure, a known one that passes and a planted mistake that nobody notices are wrong, and what was not run is counted', () => {
  const checked = (result: Checked['result']): Checked => ({ name: `//a:${result}`, test: '//a:b', rule: 'program_test', result, note: '', seconds: 1 });
  assert.deepEqual(judge((['ok', 'ok', 'excepted', 'not-run'] as const).map(checked)), { result: 'pass', counts: { checks: 4, ok: 2, excepted: 1, 'not-run': 1 } });
  assert.deepEqual(judge((['ok', 'FAILED', 'stale'] as const).map(checked)), {
    result: 'fail',
    reason: "2 of 3 checks are wrong: //a:FAILED, //a:stale passes, though a list says that it doesn't",
    counts: { checks: 3, ok: 1, FAILED: 1, stale: 1 },
  });
  for (const result of ['FAILED', 'not-run'] as const) {
    assert.deepEqual(judge([checked('ok')], [checked('ok'), checked(result)]), { result: 'fail', reason: `1 of 3 checks are wrong: //a:${result}`, counts: { checks: 1, ok: 1, planted: 2 } });
  }
  assert.deepEqual(judge([checked('ok')], [checked('ok')]), { result: 'pass', counts: { checks: 1, ok: 1, planted: 1 } });
});
