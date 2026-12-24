/* Tests of the parts of the judge of the official tests' programs that need no compiler. */
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import type { OfficialCrate } from '../../chain/crates.ts';
import { writeAll } from '../../chain/test/lib/files.ts';
import { type Defect, readLedger } from '../lib/ledger.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { withFault } from '../mir/lib/planted.ts';
import { type Run, type Way, WAYS } from '../mir/lib/programs.ts';
import { checkCounts, NEED_TAIL_CALLS, type Open, readNotApplicable, readOpen, waysFor } from '../vectors/lib/counts.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { batchesOf, type Executable, findUnjudged, type Group, groupPrograms, type Judged, outcomeOf, whatIsWrong, type Wrong } from '../vectors/lib/judge.ts';
import { PLANTED } from '../vectors/lib/planted.ts';
import { countExecutables, type Expected, findTests } from '../vectors/lib/tests.ts';
import { changesOf, filesOf, foldersOf, merge, ownCrates, PATCHES, programOf, withPublicMain } from '../vectors/lib/writers.ts';
import { comparePrograms, findStored, readPinned, sourcesHash, writePinned } from '../vectors/lib/written.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-vectors-test-'));
after(() => rmSync(work, { recursive: true }));

const [HASH, OTHER] = ['a'.repeat(64), 'b'.repeat(64)];

function expected(output: string, status = 0, input?: string): Expected {
  return { name: 'x', output: Buffer.from(output), status, input: input === undefined ? undefined : Buffer.from(input) };
}

function build(name: string): string {
  return `load("//a:defs.bzl", "printing_test")\n\nprinting_test(\n    name = "${name}",\n    deps = [\n        "//b/c",\n    ],\n)\n`;
}

test('a test is a folder with what its executables have to do', () => {
  const rattle = join(work, 'rattle');
  writeAll(rattle, {
    'compiler/backend/one/runs/BUILD.bazel': build('one_runs'),
    'compiler/backend/one/runs/runs/b.stdout': 'text\n',
    'compiler/backend/one/runs/runs/b.stdin': 'input',
    'compiler/backend/one/runs/runs/b.status': '-5\n',
    'compiler/backend/one/runs/runs/a.stdout': '',
    'compiler/backend/one/runs/runs/a.status': '42',
    'compiler/backend/one/runs/stdout': 'not this',
    'compiler/backend/also/BUILD.bazel': build('also'),
    'compiler/backend/also/runs/c.stdout': 'y',
    'compiler/backend/also/other.stdout': 'not this',
    'compiler/other/runs/d.stdout': 'not this',
  });
  const tests = findTests(rattle);
  assert.deepEqual(tests.map(({ id, label }) => [id, label]), [['also', 'compiler/backend/also:also'], ['one/runs', 'compiler/backend/one/runs:one_runs']]);
  assert.equal(countExecutables(tests), 3);
  assert.deepEqual(tests[1]?.expected, [
    { name: 'a', output: Buffer.from(''), status: 42, input: undefined },
    // A shell gives a program that SIGTRAP ended this status.
    { name: 'b', output: Buffer.from('text\n'), status: 133, input: Buffer.from('input') },
  ]);
  writeFileSync(join(rattle, 'compiler/backend/also/runs/c.status'), 'none');
  assert.throws(() => findTests(rattle), /c\.status has no exit status/);
  rmSync(join(rattle, 'compiler/backend/also/runs/c.status'));
  writeFileSync(join(rattle, 'compiler/backend/also/BUILD.bazel'), build('also') + build('second'));
  assert.throws(() => findTests(rattle), /also\/BUILD\.bazel doesn't have one target/);
});

test('the crates to compile are those that are changed or not in the pack, and all above them', () => {
  const crate = (label: string, ...dependencies: string[]): OfficialCrate => ({ label, name: label.slice(label.search(/[^/:]*$/)), root: '', dependencies });
  const [core, low, middle, high, apart] = [crate('l/core'), crate('c/low', 'core'), crate('c/tests:middle', 'core', 'low'), crate('c/high', 'middle'), crate('c/apart', 'core')];
  const all = merge([[core, low, middle, high], [core, apart]]);
  assert.deepEqual(all, [core, low, middle, high, apart]);
  const namesOf = (packed: readonly string[], changed: readonly string[]): string[] => ownCrates(all, (name) => packed.includes(name), changed).map(({ name }) => name);
  const packed = all.map(({ name }) => name);
  assert.deepEqual(namesOf(packed, []), []);
  assert.deepEqual(namesOf(packed, ['c/low/src/a/b.rt']), ['low', 'middle', 'high']);
  assert.deepEqual(namesOf(packed, ['c/tests/BUILD.bazel']), ['middle', 'high']);
  assert.deepEqual(namesOf(packed, ['c/lower/src/a.rt', 'c/low/README.md']), []);
  assert.deepEqual(namesOf(['core', 'low', 'middle', 'high'], []), ['apart']);
});

test('the folders of a patch are those of its files, each only once', () => {
  const patch = '--- a/rattle/x/src/a.rt\n+++ b/rattle/x/src/a.rt\n+++ b/rattle/x/src/deep/b.rt\n--- /dev/null\n+++ b/rattle/x/BUILD.bazel\n+++ b/rattle/xy/c.rt\n';
  assert.deepEqual(filesOf(patch), ['x/src/a.rt', 'x/src/deep/b.rt', 'x/BUILD.bazel', 'xy/c.rt']);
  assert.deepEqual(foldersOf(filesOf(patch)), ['x', 'xy']);
  assert.throws(() => filesOf('+++ b/logic/a\n'), /the patch changes logic\/a, which isn't below rattle\//);
  assert.equal(changesOf('what it is for\n\ndiff --git a/x b/x\n+diff --git\n'), 'diff --git a/x b/x\n+diff --git\n');
  assert.throws(() => changesOf('only text'), /the patch changes nothing/);
  for (const file of PATCHES) assert.ok(filesOf(readFileSync(file, 'utf8')).length > 1, file);
});

test('one program has all tests, and its name says which one runs', () => {
  assert.equal(withPublicMain('use a;\n\nfn main() {\n    b();\n}\n'), 'use a;\n\npub fn run_official_test() {\n    b();\n}\n');
  assert.throws(() => withPublicMain('fn main() -> u8 {\n'), /a test has 0 lines fn main\(\) \{, and not one/);
  const source = programOf(['one', 'two']);
  assert.match(source, /Some\("one"\) => one::run_official_test\(\),\n +Some\("two"\) => two::run_official_test\(\),\n/);
});

test('executables that are one program and have to do the same are judged once', () => {
  const [first, second] = [join(work, 'first'), join(work, 'second')];
  writeFileSync(first, 'a program');
  writeFileSync(second, 'another');
  const of = (id: string, mir: string, own: Expected, ways: readonly Way[] = WAYS): Executable => ({ id, mir, expected: own, ways });
  const executables = [of('a', first, expected('y')), of('b', second, expected('y')), of('c', first, expected('y')), of('d', first, expected('y', 1)), of('e', first, expected('y', 0, 'in')), of('f', first, expected('n')), of('g', first, expected('y'), ['O1'])];
  assert.deepEqual(groupPrograms(executables).map(({ ids, bytes }) => [ids.join(' '), bytes]), [['a c', 9], ['b', 7], ['d', 9], ['e', 9], ['f', 9], ['g', 9]]);
});

test('the largest programs come first, and a batch has no more than fits', () => {
  const mebibyte = 1 << 20;
  const sizes = [1, 5, 9, 2, 3].map((size) => ({ ids: [String(size)], expected: expected(''), mir: '', ways: WAYS, bytes: size * mebibyte }));
  assert.deepEqual(batchesOf(sizes).map((batch) => batch.map(({ ids }) => ids[0])), [['9'], ['5'], ['3', '2', '1']]);
  const many = Array.from({ length: 250 }, (_, index) => ({ ids: [String(index)], expected: expected(''), mir: '', ways: WAYS, bytes: 1 }));
  assert.deepEqual(batchesOf(many).map(({ length }) => length), [100, 100, 50]);
  assert.deepEqual(batchesOf([]), []);
});

test('a program is wrong if it prints something else, ends otherwise or did not run twice', () => {
  const run = (stack: string, ended: string, output: string): Run => ({ name: 'p0', stack, ended, output: Buffer.from(output) });
  const wanted = expected('one\ntwo\ny\n', 7);
  assert.deepEqual(whatIsWrong(wanted, [run('00', '7', 'one\ntwo\ny\n'), run('a5', '7', 'one\ntwo\ny\n')]), []);
  assert.deepEqual(whatIsWrong(wanted, [run('00', '132', 'one\n')]), [
    'with 00 in its stack, from line 2 on it printed "", and not "two", "y", ""',
    'with 00 in its stack, it ended with 132, and not 7',
    'there is no run with a5 in its stack',
  ]);
  assert.deepEqual(whatIsWrong(expected('y\n'), [run('00', 'time', 'y\n'), run('a5', '0', 'a\nb\nc\nd\ny\n')]), [
    'with 00 in its stack, it ended with time, and not 0',
    'with a5 in its stack, from line 1 on it printed "a", "b", "c", and 3 more lines, and not "y", ""',
  ]);
});

test('a program that did not run in one of its ways is wrong, unless it could not be built', () => {
  const group = (id: string, ways: readonly Way[]): Group => ({ ids: [id, `${id}-again`], expected: expected(''), mir: id, ways, bytes: 1 });
  const [first, second] = [group('a', WAYS), group('b', ['O3'])];
  const of = (one: Group, ...ways: Way[]): Judged[] => ways.map((way) => ({ group: one, way }));
  const all = [...of(first, ...WAYS), ...of(second, 'O3')];
  const missingOf = (judged: readonly Judged[], wrong: readonly Wrong[] = []): string[] => findUnjudged([first, second], { judged, wrong }).map(({ id, way }) => `${id} ${way}`);
  assert.deepEqual(missingOf(all), []);
  assert.deepEqual(missingOf([...of(first, 'O1'), ...of(second, 'O3')]), ['a O3', 'a-again O3', 'a llvm-O3', 'a-again llvm-O3']);
  assert.deepEqual(missingOf(of(second, 'O3', 'O1'), [{ id: 'a', way: 'O1', what: 'uncompiled: x' }]), ['a O3', 'a-again O3', 'a llvm-O3', 'a-again llvm-O3']);
  // One that is refused has no code for any way.
  assert.deepEqual(missingOf(of(second, 'O3'), [{ id: 'a', way: undefined, what: 'refused: x' }]), []);
  assert.deepEqual(missingOf(of(first, ...WAYS)), ['b O3', 'b-again O3']);
});

test('one wrong program is enough to fail', () => {
  const counts = { programs: 3 };
  assert.deepEqual(outcomeOf([], counts), { result: 'pass', counts });
  const wrong: Wrong[] = [{ id: 'a', way: 'O1', what: 'wrong: x' }, { id: 'a', way: 'O3', what: 'wrong: y' }, { id: 'b', way: undefined, what: 'refused: z\nmore' }];
  assert.deepEqual(outcomeOf(wrong.slice(2), counts), { result: 'fail', reason: '1 programs are wrong, the first: b is refused: z | more', counts });
  assert.deepEqual(outcomeOf(wrong, counts), { result: 'fail', reason: '2 programs are wrong, the first: a as O1 is wrong: x', counts });
});

test('a kept program is only found if it has the hash that it is named by', () => {
  const folder = join(work, 'store');
  const hash = sha256('a program');
  writeAll(folder, { [hash]: 'a program', [HASH]: 'a program' });
  assert.equal(findStored(hash, folder), join(folder, hash));
  assert.equal(findStored(HASH, folder), undefined);
  assert.equal(findStored(OTHER, folder), undefined);
});

test('hashes are written in the order of the names, and read again', () => {
  const file = join(work, 'programs.json');
  writePinned({ sources: HASH, programs: new Map([['b', OTHER], ['a', HASH]]) }, file);
  assert.deepEqual([...readPinned(file).programs], [['a', HASH], ['b', OTHER]]);
  assert.equal(readPinned(file).sources, HASH);
  writeFileSync(file, JSON.stringify({ format: 1, sources: HASH, programs: { a: 'x' } }));
  assert.throws(() => readPinned(file), /has no hash for a/);
  writeFileSync(file, JSON.stringify({ format: 1, programs: {} }));
  assert.throws(() => readPinned(file), /doesn't have the format 1/);
  const found = new Map([['a', HASH], ['b', HASH], ['d', HASH]]);
  assert.deepEqual(comparePrograms(new Map([['a', HASH], ['b', OTHER], ['c', HASH]]), found), ['b is another program', 'nothing wrote c', 'd is new']);
});

test('each executable is judged or left out for a reason, and not both', () => {
  const tests = [{ id: 't', label: 't:t', expected: [{ ...expected(''), name: 'a' }, { ...expected(''), name: 'b' }] }];
  const programs = (...ids: string[]): ReadonlyMap<string, string> => new Map(['alignment', ...ids].map((id) => [id, HASH]));
  assert.deepEqual(checkCounts(tests, programs('t/a', 't/b'), new Map(), new Map()), { result: 'pass', counts: { official: 2, judged: 2, 'open defects': 0, 'not applicable': 0 } });
  assert.deepEqual(checkCounts(tests, programs('t/a'), new Map([['t/b', 'why']]), new Map()), { result: 'pass', counts: { official: 2, judged: 1, 'open defects': 0, 'not applicable': 1 } });
  assert.deepEqual(checkCounts(tests, programs('t/a', 't/b'), new Map(), new Map([['t/b', { number: 9, ways: WAYS }]])), { result: 'pass', counts: { official: 2, judged: 2, 'open defects': 1, 'not applicable': 0 } });
  const reasonOf = (ids: readonly string[], out: readonly string[], open: readonly string[] = []): string => {
    const outcome = checkCounts(tests, programs(...ids), new Map(out.map((id) => [id, 'why'])), new Map(open.map((id) => [id, { number: 9, ways: WAYS }])));
    return outcome.result === 'pass' ? '' : outcome.reason;
  };
  assert.match(reasonOf(['t/a'], []), /t\/b is neither judged nor left out/);
  assert.match(reasonOf(['t/a', 't/b'], ['t/b']), /t\/b is left out, but its test writes a program that can be judged/);
  assert.match(reasonOf(['t/a', 't/b', 't/c'], []), /t\/c is judged, but the official source has no such executable/);
  assert.match(reasonOf(['t/a', 't/b'], ['t/c']), /t\/c is left out, but the official source has no such executable/);
  assert.match(reasonOf(['t/a', 't/b'], [], ['t/c']), /the defect 9 is about t\/c, which has no program/);
  assert.equal(checkCounts(tests, new Map([['t/a', HASH], ['t/b', HASH]]), new Map(), new Map()).result, 'fail');
});

test('a program is only passed over for a defect that is open', () => {
  const defect: Defect = { seed: '1', program: null, rootCause: null, class: null, component: 'c', foundBy: 'x', fix: null, test: null, severity: 2, state: 'open' };
  const entries = [{ number: 3, defect }, { number: 4, defect: { ...defect, state: 'closed' as const } }, { number: 5, defect }];
  const file = join(work, 'open-defects.json');
  const read = (defects: unknown): ReadonlyMap<string, Open> => {
    writeFileSync(file, JSON.stringify({ format: 1, defects }));
    return readOpen(entries, file);
  };
  const of = (programs: readonly string[], ways: readonly string[] = ['O3']): object => ({ ways, programs });
  assert.deepEqual([...read({ 3: of(['a', 'b']), 5: of(['c'], ['O1', 'llvm-O3']) })], [['a', { number: 3, ways: ['O3'] }], ['b', { number: 3, ways: ['O3'] }], ['c', { number: 5, ways: ['O1', 'llvm-O3'] }]]);
  assert.deepEqual([...read({})], []);
  assert.throws(() => read({ 4: of(['a']) }), /the defect 4, which isn't open/);
  assert.throws(() => read({ 6: of(['a']) }), /the defect 6, which isn't open/);
  for (const none of [of([]), [], { programs: ['a'] }]) assert.throws(() => read({ 3: none }), /no programs for the defect 3, or no ways/);
  for (const ways of [[], ['O2'], ['O1', 'O2'], ['O1', 'O1']]) assert.throws(() => read({ 3: of(['a'], ways) }), /has ways for the defect 3 that aren't some of O1, O3, llvm-O3/);
  assert.throws(() => read({ 3: of(['a']), 5: of(['a']) }), /has a twice/);
});

test('a program is judged in all ways but those in which it shows an open defect or keeps frames that it has no room for', () => {
  const open = new Map([['a', { number: 3, ways: ['O3'] as const }], ['b', { number: 4, ways: WAYS }]]);
  const [leaving = ''] = NEED_TAIL_CALLS;
  assert.deepEqual(waysFor('a', WAYS, open), ['O1', 'llvm-O3']);
  assert.deepEqual(waysFor('b', WAYS, open), []);
  assert.deepEqual(waysFor('c', ['O3', 'O1'], open), ['O3', 'O1']);
  assert.deepEqual(waysFor(leaving, WAYS, open), ['O3', 'llvm-O3']);
});

test('an executable is only left out for one of two reasons, and with a text', () => {
  const file = join(work, 'not-applicable.json');
  const read = (value: unknown): ReadonlyMap<string, string> => {
    writeFileSync(file, JSON.stringify(value));
    return readNotApplicable(file);
  };
  assert.deepEqual([...read({ format: 1, 'x86-code': { a: 'b' }, 'no-program': { c: 'd' } })], [['a', 'b'], ['c', 'd']]);
  assert.throws(() => read({ format: 1, 'x86-code': {}, 'no-program': {}, slow: {} }), /may only have/);
  assert.throws(() => read({ format: 1, 'x86-code': {} }), /has no list no-program/);
  assert.throws(() => read({ format: 1, 'x86-code': { a: ' ' }, 'no-program': {} }), /doesn't say why a is left out/);
  assert.throws(() => read({ format: 1, 'x86-code': { a: 'b' }, 'no-program': { a: 'b' } }), /has a twice/);
});

test('what this repository has fits together', () => {
  const { sources, programs } = readPinned();
  for (const id of [...NEED_TAIL_CALLS, ...readOpen(readLedger(REPOSITORY)).keys()]) assert.ok(programs.has(id), id);
  // If this fails, a patch or `alignment.rs` has changed. Run: node judge/vectors/run.ts --pin
  assert.equal(sources, sourcesHash());
  for (const { fault, program } of PLANTED) {
    assert.ok(programs.has(program), program);
    const source = readFileSync(join(REPOSITORY, fault.file), 'utf8');
    assert.notEqual(withFault(source, fault), source);
  }
});
