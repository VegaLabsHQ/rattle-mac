/* Tests of how the results of AnTT's own tests are read and held to the list. The tests themselves are run by
 * `node judge/proof/run.ts antt`. */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { shortTarget, withLinuxNames } from '../proof/antt.ts';
import { runDocumentTests, runWithRetry, type TestProgram } from '../proof/antt-programs.ts';
import { compareFailures, compareFiles, compareIgnored, needCalm, readResults, readSkipped } from '../proof/antt-results.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-antt-test-'));
after(() => rmSync(work, { recursive: true }));

/** What a program of tests prints when all its tests pass. */
function passing(passed: number): string {
  return `\nrunning ${passed} tests\n\ntest result: ok. ${passed} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n`;
}

/** What a program of tests prints when some of its tests fail. */
function failing(failures: Readonly<Record<string, string>>, passed: number, count = Object.keys(failures).length): string {
  const lines = Object.entries(failures).map(([name, said]) => `---- ${name} stdout ----\n\n${said}\n\n`);
  const names = Object.keys(failures).map((name) => `    ${name}\n`);
  return `\nrunning ${passed + count} tests\ntest a ... ok\ntest b ... ignored\ntest c::d ... ignored, it takes a minute\n\nfailures:\n\n${lines.join('')}\nfailures:\n${names.join('')}\ntest result: FAILED. ${passed} passed; ${count} failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\n`;
}

test('the results of a program have what it said of each test that failed', () => {
  assert.deepEqual(readResults(passing(2)), { passed: 2, ignored: [], failed: new Map() });
  assert.deepEqual(readResults(failing({ 'a::one': 'no room', 'b::two': 'left: 1\n right: 2' }, 5)), { passed: 5, ignored: ['b', 'c::d'], failed: new Map([['a::one', 'no room'], ['b::two', 'left: 1\n right: 2']]) });
  assert.equal(readResults('walks: ok\n'), undefined);
});

test('a result that a test prints of another program does not count', () => {
  const inner = 'running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.00s';
  assert.deepEqual(readResults(failing({ outer: inner }, 3)), { passed: 3, ignored: ['b', 'c::d'], failed: new Map([['outer', inner]]) });
});

test('a failure of which nothing is told is an error', () => {
  assert.throws(() => readResults(failing({ told: 'why' }, 3, 2)), /says that 2 tests failed, and tells of 1: told/);
});

test('an ignored test of which nothing is told is an error', () => {
  assert.throws(() => readResults(passing(2).replace('0 ignored', '1 ignored')), /says that 1 tests were ignored, and tells of 0/);
});

test('only the tests that say so run again', () => {
  assert.deepEqual(needCalm(new Map([['slow', '[needs a calm machine] it took 3 s'], ['wrong', 'left: 1']])), ['slow']);
});

test('each failure has to be in the list with its reason, and each test of the list has to fail', () => {
  const listed = [{ test: 'p:t full', says: '/dev/full', reason: 'none' }];
  assert.deepEqual(compareFailures(new Map([['p:t full', 'it opens: /dev/full']]), listed), []);
  assert.deepEqual(compareFailures(new Map([['p:t full', 'left: 1']]), listed), [`p:t full failed, but doesn't say "/dev/full" as the list has it:\nleft: 1`]);
  assert.deepEqual(compareFailures(new Map([['p:t full', '/dev/full'], ['p:t other', '/dev/full']]), listed), ['p:t other failed:\n/dev/full']);
  assert.deepEqual(compareFailures(new Map(), listed), [`p:t full is in the list, but it didn't fail`]);
});

test('the tests that were left out have to be those of the list', () => {
  const listed = [{ test: 'p:t long', reason: 'none' }];
  assert.deepEqual(compareIgnored(['p:t long'], listed), []);
  assert.deepEqual(compareIgnored(['p:t new'], listed), [`p:t new was ignored, and isn't in the list`, `p:t long is in the list, but it wasn't ignored`]);
});

test('each file with tests that need Linux has to be in the list, and to use what the list says', () => {
  const antt = join(work, 'antt');
  const files = {
    'crates/a/tests/whole.rs': '#![cfg(target_os = "linux")]\n#[test]\nfn a() {}\n',
    'crates/a/src/part.rs': '#[test]\n#[cfg(all(target_os = "linux", not(miri)))]\nfn a() {}\n',
    'kernels/k/tests/ends.rs': 'fn main() { if !cfg!(target_os = "linux") { return; } }\n',
    'crates/a/src/lib.rs': '#[cfg(target_os = "linux")]\nfn no_test() {}\n',
    'crates/a/tests/both.rs': '#[cfg(any(target_os = "linux", target_os = "macos"))]\n#[test]\nfn a() {}\n',
    'tools/t/tests/full.rs': 'fn a() { open("/dev/full"); }\n',
    'crates/a/tests/a/fails.rs': '#[test]\nfn a() { read("/proc/self/status"); }\n',
    'crates/a/tests/ported.rs': '#[cfg(not(target_os = "macos"))]\nfn a() { read("/proc/self/status"); }\n',
    'crates/a/tests/told.rs': '// "/proc/self/status" is not read\n#[test]\nfn a() {}\n',
  };
  for (const [file, text] of Object.entries(files)) {
    mkdirSync(dirname(join(antt, file)), { recursive: true });
    writeFileSync(join(antt, file), text);
  }
  const listed = ['crates/a/tests/whole.rs', 'crates/a/src/part.rs', 'kernels/k/tests/ends.rs'].map((file) => ({ file, uses: 'target_os = "linux"', reason: 'none' }));
  const full = { file: 'tools/t/tests/full.rs', uses: '/dev/full', reason: 'none' };
  const tests = [{ test: 'a:program fails::a', says: 'none', reason: 'none' }];
  const missing = (file: string): string => `${file} has tests that need Linux, and isn't in the list`;
  assert.deepEqual(compareFiles(antt, { tests, files: [...listed, full] }), []);
  assert.deepEqual(compareFiles(antt, { tests, files: listed.slice(1) }).toSorted(), [missing('crates/a/tests/whole.rs'), missing('tools/t/tests/full.rs')]);
  assert.deepEqual(compareFiles(antt, { tests: [], files: [...listed, full] }), [missing('crates/a/tests/a/fails.rs')]);
  assert.deepEqual(compareFiles(antt, { tests, files: [...listed, { ...full, uses: '/proc/' }, { ...full, file: 'crates/gone.rs' }] }), [
    'tools/t/tests/full.rs is in the list, but there is no "/proc/" in it',
    'crates/gone.rs is in the list, but there is no "/dev/full" in it',
  ]);
});

test('an entry of the list without a reason, or with anything else, is refused', () => {
  const file = join(work, 'skipped.json');
  const entry = { test: 'p:t a', says: 'b', reason: 'c' };
  const write = (tests: unknown): void => writeFileSync(file, JSON.stringify({ tests, ignored: [], files: [] }));
  write([entry]);
  assert.deepEqual(readSkipped(file), { tests: [entry], ignored: [], files: [] });
  for (const wrong of [[{ ...entry, reason: '' }], [{ ...entry, more: 'd' }], [{ test: 'p:t a', says: 'b' }], {}, undefined]) {
    write(wrong);
    assert.throws(() => readSkipped(file), /tests must be a list of objects with the texts test, says, reason/);
  }
});

/** A package with a program of tests that is this shell script. It gets the names of the tests that run again. */
function program(name: string, script: string, manifest = ''): TestProgram {
  const folder = join(work, name);
  mkdirSync(folder);
  writeFileSync(join(folder, 'Cargo.toml'), `[package]\nname = "p"\n\n[[test]]\nname = "${name}"\n${manifest}`);
  writeFileSync(join(folder, 'first.txt'), failing({ slow: '[needs a calm machine] it took 3 s', full: '/dev/full' }, 4));
  writeFileSync(join(folder, 'one.txt'), passing(1));
  writeFileSync(join(folder, 'none.txt'), passing(0));
  writeFileSync(join(folder, 'run.sh'), `#!/bin/sh\n${script}\n`, { mode: 0o755 });
  return { name: `p:${name}`, file: join(folder, 'run.sh'), folder };
}

const LIMITS = { bytes: 2.5e8, seconds: 60 };
const runs = (it: TestProgram): ReturnType<typeof runWithRetry> => runWithRetry(it, {}, work, LIMITS);

test('a test that needs a calm machine runs again alone, and only its second result counts', async () => {
  const { bytes, ...again } = await runs(program('calm', `[ $# = 0 ] && cat first.txt && exit 101; [ "$*" = '--exact slow' ] && [ "$RUST_TEST_THREADS" = 1 ] && cat one.txt`));
  assert.ok(bytes < LIMITS.bytes);
  assert.deepEqual(again, { passed: 5, ignored: ['p:calm b', 'p:calm c::d'], failed: new Map([['p:calm full', '/dev/full']]), retried: 1 });
  const slower = join(work, 'slower.txt');
  writeFileSync(slower, '\nrunning 1 test\n\nfailures:\n\n---- slow stdout ----\n\n[needs a calm machine] it took 4 s\n\n\nfailures:\n    slow\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3 filtered out; finished in 4.00s\n');
  const twice = await runs(program('twice', `[ $# = 0 ] && cat first.txt || cat ${slower}; exit 101`));
  assert.deepEqual([twice.passed, twice.retried, [...twice.failed]], [4, 1, [['p:twice full', '/dev/full'], ['p:twice slow', '[needs a calm machine] it took 4 s']]]);
  await assert.rejects(runs(program('lost', '[ $# = 0 ] && cat first.txt && exit 101; cat none.txt')), /p:lost.again ran 0 of the 1 tests that it was to run/);
});

test('a program that ends in another way than its results say has not passed', async () => {
  await assert.rejects(runs(program('killed', 'cat one.txt; kill -9 $$')), /p:killed ended with exit code 1, and 0 of its tests failed[^]*terminated abnormally/);
  await assert.rejects(runs(program('silent', 'echo done')), /p:silent ended with exit code 0 and gave no result[^]*done/);
});

test('a program without a harness passes if it ends well', async () => {
  const plain = 'harness = false\n';
  assert.equal((await runs(program('plain', 'echo done', plain))).passed, 1);
  await assert.rejects(runs(program('panics', 'echo panicked >&2; exit 101', plain)), /p:panics ended with exit code 101 and gave no result[^]*panicked/);
});

/** A program of the tests a, b, c and d that holds `megabytes` for each test that it runs, and notes which it runs. */
function holding(name: string, megabytes: number): TestProgram {
  const it = program(name, `exec "${process.execPath}" "$(dirname "$0")/fake.js" "$@"`);
  const fake = `const args = process.argv.slice(2);
    const all = ['a', 'b', 'c', 'd'];
    if (args.join(' ') === '--list --format terse') { console.log(all.map((test) => test + ': test').join('\\n')); process.exit(0); }
    const names = args[0] === '--exact' ? args.slice(1) : all;
    require('node:fs').appendFileSync(__dirname + '/runs.txt', names.join(' ') + '\\n');
    const held = Buffer.alloc(${megabytes} * names.length * 1e6, 1);
    setTimeout(() => console.log(require('node:fs').readFileSync(__dirname + '/one.txt', 'utf8').replaceAll('1', String(names.length + held.length * 0))), 1500);`;
  writeFileSync(join(it.folder, 'fake.js'), fake);
  return it;
}

test('tests that take too much memory together run again in halves, each in a program of its own', async () => {
  // Node itself has a footprint of some 15 MB.
  const halves = holding('halves', 80);
  assert.equal((await runs(halves)).passed, 4);
  assert.equal(readFileSync(join(halves.folder, 'runs.txt'), 'utf8'), 'a b c d\na b\nc d\n');
  const quarters = holding('quarters', 150);
  assert.equal((await runs(quarters)).passed, 4);
  assert.equal(readFileSync(join(quarters.folder, 'runs.txt'), 'utf8'), 'a b c d\na b\na\nb\nc d\nc\nd\n');
  await assert.rejects(runs(holding('large', 300)), /p:large.1.1 took more than 0.25 GB with one test/);
});

test('the tests in documents are those of all programs that cargo runs', async () => {
  const run = (it: TestProgram): ReturnType<typeof runDocumentTests> => runDocumentTests(it, [], {}, work, LIMITS);
  const left = 'running 2 tests\\ntest src/lib.rs - a (line 3) ... ignored\\ntest src/lib.rs - b (line 9) ... ok\\n\\ntest result: ok. 1 passed; 0 failed; 1 ignored;\\n';
  const { passed, ignored } = await run(program('documents', `cat one.txt; printf '${left}'`));
  assert.deepEqual([passed, ignored], [2, ['p:documents src/lib.rs - a (line 3)']]);
  await assert.rejects(run(program('empty', 'echo done')), /p:empty ran no program/);
  await assert.rejects(run(program('broken', 'cat one.txt; exit 101')), /p:broken ended with exit code 101/);
});

/** Whether a disk is mounted at a folder. */
function isMounted(folder: string): boolean {
  return execFileSync('/sbin/mount', { encoding: 'utf8' }).split('\n').some((line) => line.includes(` on ${folder} (`));
}

test('the disk for the files of the tests tells a from A, and goes away after them', async () => {
  const image = join(work, 'names.sparseimage');
  const folder = await withLinuxNames(image, async (disk) => {
    // The shell that starts the child that removes the disk has ended by now.
    await sleep(1000);
    assert.equal(isMounted(disk), true);
    writeFileSync(join(disk, 'a'), '');
    writeFileSync(join(disk, 'A'), '');
    assert.deepEqual(readdirSync(disk).filter((name) => name.toLowerCase() === 'a').sort(), ['A', 'a']);
    return disk;
  });
  assert.equal(isMounted(folder), false);
  assert.equal(existsSync(folder), false);
  assert.equal(existsSync(image), false);
});

test('the disk goes away even when the tree of processes that used it is killed', async () => {
  const image = join(work, 'killed.sparseimage');
  const using = `import { withLinuxNames } from ${JSON.stringify(join(import.meta.dirname, '../proof/antt.ts'))};
    await withLinuxNames(${JSON.stringify(image)}, (disk) => { console.log(disk); return new Promise(() => setInterval(() => {}, 1000)); });`;
  const user = spawn(process.execPath, ['--input-type=module', '-e', using], { stdio: ['ignore', 'pipe', 'inherit'] });
  // Kills it with all its descendants, as a stopped task is ended.
  const killTree = (): void => {
    const parents = new Map(execFileSync('/bin/ps', ['-Ao', 'pid=,ppid='], { encoding: 'utf8' }).trim().split('\n').map((line) => line.trim().split(/\s+/).map(Number) as [number, number]));
    const tree = (pid: number): number[] => [pid, ...[...parents].filter(([, parent]) => parent === pid).flatMap(([child]) => tree(child))];
    for (const pid of tree(user.pid ?? 0)) process.kill(pid, 'SIGKILL');
  };
  let folder = '';
  try {
    const [said]: unknown[] = await once(user.stdout, 'data');
    folder = String(said).trim();
    await sleep(1000);
    assert.equal(isMounted(folder), true);
    killTree();
    // The child that removes the disk is no longer one of ours, so nothing tells when it ends.
    for (const end = Date.now() + 30_000; existsSync(image) && Date.now() < end; ) await sleep(200);
    assert.equal(isMounted(folder), false);
    assert.equal(existsSync(image), false);
  } finally {
    if (user.exitCode === null && user.signalCode === null) killTree();
    if (folder !== '' && isMounted(folder)) execFileSync('/usr/bin/hdiutil', ['detach', '-quiet', '-force', folder]);
  }
});

test('cargo builds in a folder with a short path, which leads to the target folder of the run', () => {
  const folder = join(work, 'run');
  const link = shortTarget(folder);
  try {
    assert.ok(link.length < 40, link);
    assert.equal(readlinkSync(link), join(folder, 'target'));
    assert.equal(shortTarget(folder), link);
    unlinkSync(link);
    symlinkSync(work, link);
    assert.equal(shortTarget(folder), link);
    assert.equal(readlinkSync(link), join(folder, 'target'));
    unlinkSync(link);
    mkdirSync(link);
    assert.throws(() => shortTarget(folder), /is in the way of the link/);
  } finally {
    rmSync(link, { recursive: true, force: true });
  }
});
