/* Tests of the judge of sources, but for the runs of the two compilers. */
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { compileC, linkProgram } from '../../chain/lib/clang.ts';
import { runMeasured } from '../../chain/lib/measure.ts';
import { closedRange, depthsOf, readRattle, readRustc, splitStatements } from '../source/blank.ts';
import { classify, classifyAlone, digestOf, type Entry, readEntries, UNSETTLED } from '../source/classify.ts';
import { type Difference, differenceOf, endingOf, type Hunk, hunksOf, linesOf, shapeOf } from '../source/lib/compare.ts';
import type { DialectVerdict } from '../source/lib/dialect.ts';
import type { Verdict } from '../source/lib/judge.ts';
import { blankLines, countLines, crateText, dropCases, type Program, readProgram, twinOf } from '../source/lib/program.ts';
import { findRefused, takeOut } from '../source/lib/prune.ts';
import { removalsOf } from '../source/lib/reduce.ts';
import { summarize, summarizeOfficial } from '../source/lib/report.ts';
import { readRuns, type Run, type Way } from '../source/lib/runs.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-source-test-'));
after(() => rmSync(work, { recursive: true }));

/** What both compilers were given for the two files of what they said, `lib/source-rustc.jsonl` and `lib/source-rattle.txt`. */
const PROGRAM = `pub mod part101 { use std::fmt::Debug; 
pub fn double(x: u8) -> u8 { x + x } 
#[macro_export] macro_rules! half { ($e:expr) => { $e / 2u8 }; } 
} 
mod case101 { use crate::part101::*; pub fn run() { 
show(double(1));
} } 
mod part102 { 
pub fn third() -> u8 { 3 } 
} 
mod case102 { use crate::part102::*; pub fn run() { 
let s = String::from("a{"); drop(s);
if third() == 2 { 
show("x");
}
} } `;

const fixture = (name: string): string => readFileSync(join(import.meta.dirname, 'lib', name), 'utf8');

/** The lines of a program that have code. */
const left = ({ lines }: Program): string[] => lines.filter((line) => line.trim() !== '').map((line) => line.trim());

test('the errors of rustc are read with the line that a macro of another file was used on', () => {
  const { placed, others } = readRustc(fixture('source-rustc.jsonl'), 'rust/app/root.rs');
  assert.deepEqual(placed.map(({ line, message }) => `${line} ${message}`), ['7 cannot find function `missing` in this scope', '10 cannot divide `&str` by `u8`', '12 mismatched types', '16 mismatched types']);
  // The line that only counts the errors is none.
  assert.deepEqual(others, []);
  // One without a place in the file is kept apart.
  assert.deepEqual(readRustc(fixture('source-rustc.jsonl'), 'rust/other/root.rs').others.length, 4);
  assert.deepEqual(readRustc('warning: no JSON\n{"message":"unused","level":"warning","spans":[]}\n', 'root.rs'), { placed: [], others: [] });
});

test('the errors of our compiler are read with their first place in the file', () => {
  const { placed, others } = readRattle(fixture('source-rattle.txt'), 'rattle/app/root.rt');
  assert.deepEqual(placed.map(({ line, message }) => `${line} ${message}`), ['7 nothing named `missing` is in scope', "10 `&str` doesn't implement `Div<u8>`", '12 expected `u8`, found `&str`', '16 expected `u16`, found `u8`']);
  assert.deepEqual(others, []);
  assert.deepEqual(readRattle('error: the program is too large\n', 'root.rt'), { placed: [], others: ['the program is too large'] });
});

test('brackets in text, comments and lifetimes do not count', () => {
  const depths = depthsOf(["fn f<'a>(x: &'a str) {", "let a = ('{', '\\'', \"}\\\"{\", b'(', r#\"\"{\"#);", '/* { */ g(a) // {', '}']);
  assert.deepEqual(depths.map(({ start, end }) => [start, end]), [[0, 1], [1, 1], [1, 1], [1, 0]]);
});

test('a line that opens a bracket goes with the lines up to the one that closes it', () => {
  const lines = ['a();', 'if x {', 'b();', '} else {', 'c();', '}', 'd(', '1);'];
  const [depths, all] = [depthsOf(lines), { first: 0, last: lines.length - 1 }];
  assert.deepEqual(lines.map((_, line) => closedRange(depths, line, all)).map((range) => range && [range.first, range.last]), [[0, 0], [1, 5], [2, 2], [1, 5], [4, 4], [1, 5], [6, 7], [6, 7]]);
  // The brackets of what is around the range are never closed in it.
  assert.equal(closedRange(depths, 3, { first: 2, last: 4 }), undefined);
});

test('the lines keep their numbers in the files of both compilers', () => {
  const program = readProgram(PROGRAM);
  assert.deepEqual(program.cases.map(({ id, modules }) => [id, ...modules.map(({ crate, first, last }) => `${crate} ${first}..${last}`)]), [[101, 'library 0..3', 'app 4..6'], [102, 'app 7..9', 'app 10..15']]);
  const files = (['library', 'app'] as const).flatMap((crate) => (['rust', 'rattle'] as const).map((language) => crateText(program, crate, language).split('\n')));
  for (const [index, line] of program.lines.entries()) {
    const [rustLibrary, rattleLibrary, rustApp, rattleApp] = files.map((file) => file[index + 1]);
    assert.equal(rustLibrary, index < 4 ? line : '');
    assert.equal(rustApp, index < 4 ? '' : line);
    assert.deepEqual([rattleLibrary, rattleApp], [rustLibrary, rustApp]);
  }
  assert.match(crateText(program, 'app', 'rust'), /101 => case101::run, 102 => case102::run, _ => panic!/);
  assert.doesNotMatch(crateText(dropCases(program, new Set([101])).program, 'app', 'rust'), /101/);
  assert.throws(() => readProgram('mod part1 { \n} \nmod case2 { \n}'), /the case 1 has no function/);
});

test('only rustc gets the other spelling', () => {
  const lines = ['pub mod part7 { ', 'pub impl Base for P as A { fn m() {} } ', '// twin: impl Sub for A {}', '} ', 'mod case7 { pub fn run() { ', 'type T = P; // twin: type T = A;', '} }'];
  const program = readProgram(lines.join('\n'));
  assert.deepEqual(crateText(program, 'library', 'rattle').split('\n').slice(1, 5), lines.slice(0, 4));
  assert.deepEqual(crateText(program, 'library', 'rust').split('\n').slice(2, 4), ['impl Base for A { fn m() {} } ', 'impl Sub for A {}']);
  assert.equal(crateText(program, 'app', 'rattle').split('\n')[6], lines[5]);
  assert.equal(crateText(program, 'app', 'rust').split('\n')[6], 'type T = A;');
});

test('functions that only rustc compiles go to a crate of their own', () => {
  const program = readProgram('mod part7 { \nunsafe extern "C" { safe fn f7(); } \n} \npub mod foreign7 { \npub extern "C" fn f7() {}\n} \nmod case7 { pub fn run() { \n} }');
  assert.deepEqual(program.cases[0]?.modules.map(({ crate }) => crate), ['app', 'foreign', 'app']);
  assert.equal(crateText(program, 'foreign', 'rust').trim(), 'pub mod foreign7 { \npub extern "C" fn f7() {}\n}');
  assert.match(crateText(program, 'app', 'rust'), /^extern crate foreign; use library::\*;\nmod part7/);
  // Without its module, the case has nothing to call.
  assert.deepEqual(blankLines(program, 'foreign', [5]).cases, [7]);
  assert.deepEqual(removalsOf(program.lines), [[1], [4]]);
});

test('the other compiler gets the spelling after a twin comment, and types for named impls', () => {
  assert.equal(twinOf('use crate::part1::A; type T = P; // twin: type T = A;'), 'type T = A;');
  assert.equal(twinOf('// twin: impl Base for A {}'), 'impl Base for A {}');
  assert.equal(twinOf('pub impl Add<u8> for P as B { type Output = u32; } pub impl Eq for P as B {}'), 'impl Add<u8> for B { type Output = u32; } impl Eq for B {}');
  assert.equal(twinOf('pub impl<T: Base> Base for T as R { }'), 'impl<T: Base> Base for R<T> { }');
  assert.equal(twinOf('#[keyed_by(Base)] pub struct K<T: Base>(pub T);'), ' pub struct K<T: Base>(pub T);');
  assert.equal(twinOf('let x = y as u8; // more'), 'let x = y as u8; // more');
});

test('refused lines are blanked, and a case goes if the brackets of its module are among them', () => {
  const program = readProgram(PROGRAM);
  // The files have one line before those of the generator, so line 7 of `app` is `show(double(1))`.
  const one = blankLines(program, 'app', [7]);
  assert.deepEqual([one.lines, one.cases, countLines(program) - countLines(one.program)], [1, [], 1]);
  const block = blankLines(program, 'app', [15]);
  assert.deepEqual([block.lines, block.cases], [1, []]);
  assert.deepEqual(blankLines(program, 'app', [14]).lines, 3);
  const whole = blankLines(program, 'app', [12, 13]);
  assert.deepEqual([whole.cases, whole.program.cases.map(({ id }) => id)], [[102], [101]]);
  assert.deepEqual(left(whole.program), left(readProgram(PROGRAM.split('\n').slice(0, 7).join('\n'))));
  // `library` has no line of the second case, and nothing is before the first line of the generator.
  assert.equal(blankLines(program, 'library', [12]).lines, 0);
  assert.equal(blankLines(program, 'app', [1]).lines, 0);
});

test('an error without a place takes out the case that it names, once no other error is left', () => {
  const program = readProgram(PROGRAM);
  const message = 'reached the recursion limit while auto-dereferencing `library::part102::S`';
  const [here, nowhere] = [{ file: 'root.rs', line: 7, message: 'wrong' }, { file: 'root.rs', line: 1, message }];
  assert.deepEqual(takeOut(program, 'app', { placed: [here, nowhere], others: [] })?.cases, []);
  assert.deepEqual(takeOut(program, 'app', { placed: [nowhere], others: [] })?.cases, [102]);
  assert.deepEqual(takeOut(program, 'app', { placed: [], others: [message] })?.cases, [102]);
  assert.equal(takeOut(program, 'app', { placed: [], others: ['this type contains itself'] }), undefined);
});

test('a case that is refused with no hint is found by leaving out others', async () => {
  const program = readProgram(Array.from({ length: 11 }, (_, index) => `mod part${index} { \n} \nmod case${index} { \n}`).join('\n'));
  for (const wrong of [[0], [6], [10], [3, 9]]) {
    let checks = 0;
    const found = await findRefused(program, async ({ cases }) => {
      checks += 1;
      return cases.some(({ id }) => wrong.includes(id));
    });
    assert.ok(wrong.includes(found), String(wrong));
    assert.ok(checks <= 6, `${checks} checks`);
  }
  await assert.rejects(findRefused(program, async ({ cases }) => cases.length === 11), /only together/);
});

const run = (output: string, ended = '0', errors = ''): Run => ({ ended, output, errors });

test('a panic and a full stack are the same for both compilers', () => {
  assert.equal(endingOf(run('', '134', "thread 'main' panicked at x"), 'rustc-O0'), 'a panic');
  assert.equal(endingOf(run('', '132', 'panicked at x'), 'O1'), 'a panic');
  assert.equal(endingOf(run('', '134', "\nthread 'main' has overflowed its stack\n"), 'rustc-O3'), 'a stack overflow');
  assert.equal(endingOf(run('', '133', 'fatal: the stack overflowed\n'), 'O3'), 'a stack overflow');
  assert.equal(endingOf(run('', '133'), 'interpret'), 'a stack overflow');
  // In our program, a function that rustc has compiled ends it as in its own.
  assert.equal(endingOf(run('', '134', "\nthread 'main' panicked at x"), 'O1'), 'a panic');
  // Our program may end with this signal for another reason, and then that isn't hidden.
  assert.equal(endingOf(run('', '133', 'fatal: the heap overflowed\n'), 'O1'), 'exit status 133');
  assert.equal(endingOf(run('', '134'), 'O1'), 'exit status 134');
});

test('lines that differ are found with few of them', () => {
  assert.deepEqual(hunksOf(['a', 'b', 'c', 'd'], ['a', 'x', 'c', 'd', 'e']), [{ expected: ['b'], actual: ['x'] }, { expected: [], actual: ['e'] }]);
  assert.deepEqual(hunksOf(['a'], ['a']), []);
  // As many lines on both sides are looked at one by one.
  assert.deepEqual(hunksOf(['a', 'b', 'c'], ['a', 'x', 'y']), [{ expected: ['b'], actual: ['x'] }, { expected: ['c'], actual: ['y'] }]);
  // One is found however long the outputs are, and wherever it is.
  const long = Array.from({ length: 9000 }, (_, index) => String(index));
  assert.deepEqual(hunksOf([...long, 'a panic'], [...long, 'exit status 0']), [{ expected: ['a panic'], actual: ['exit status 0'] }]);
  // Of too many, the first are given with a digest of all.
  const changed = (last: string): readonly Hunk[] => hunksOf(long, long.map((line, index) => (index === 8899 ? last : index > 100 && index < 8900 ? `${line}!` : line)));
  const [{ expected, actual, whole } = assert.fail(), ...others] = changed('a');
  assert.deepEqual([expected, actual, others], [['101'], ['101!'], []]);
  assert.match(whole ?? '', /^[0-9a-f]{12}$/);
  assert.deepEqual(changed('a'), changed('a'));
  assert.notDeepEqual(changed('a'), changed('b'));
  assert.equal(shapeOf({ expected: ['drop #12'], actual: [] }), shapeOf({ expected: ['drop #7'], actual: [] }));
  assert.notEqual(shapeOf({ expected: ['drop #12'], actual: [] }), shapeOf({ expected: [], actual: ['drop #12'] }));
});

test('a difference belongs to our own code before that of others', () => {
  const groupOf = (runs: readonly (readonly [Way, Run])[]): string | undefined => differenceOf(new Map(runs))?.group;
  const all = (rust0: string, rust3: string, dev: string, release: string, interpreted: Run): (readonly [Way, Run])[] => [['rustc-O0', run(rust0)], ['rustc-O3', run(rust3)], ['O1', run(dev)], ['O3', run(release)], ['interpret', interpreted]];
  assert.equal(groupOf(all('a', 'a', 'a', 'a', run('a'))), undefined);
  assert.equal(groupOf(all('a', 'a', 'b', 'b', run('b'))), 'front-end');
  assert.equal(groupOf(all('a', 'c', 'b', 'b', run('b'))), 'rustc-levels');
  assert.equal(groupOf(all('a', 'c', 'b', 'x', run('b'))), 'ours');
  // Both levels of ours agree with rustc, and all are wrong.
  assert.equal(groupOf(all('a', 'a', 'a', 'a', run('b'))), 'ours');
  assert.equal(groupOf(all('a', 'a', 'a', 'a', run('', 'undefined', 'faulted: DataRace\n'))), 'undefined');
  // It gave up, which says nothing.
  assert.equal(groupOf(all('a', 'a', 'a', 'a', run('', 'time'))), undefined);
  assert.equal(groupOf(all('a', 'a', 'a', 'a', run('', 'unsupported'))), undefined);
  // An endless output is cut off somewhere. One that ends early is another, and so is one that isn't endless.
  const lines = 'line\n'.repeat(20_000);
  assert.equal(groupOf([['rustc-O0', run(lines, 'time')], ['O1', run(`${lines}li`, 'output')]]), undefined);
  assert.equal(groupOf([['rustc-O0', run(lines, 'time')], ['O1', run(`x${lines}`, 'output')]]), 'front-end');
  assert.equal(groupOf([['rustc-O0', run(lines, 'output')], ['O1', run('line\n', 'time')]]), 'front-end');
  assert.equal(groupOf([['rustc-O0', run(lines, 'output')], ['O1', run('', 'time')]]), 'front-end');
  assert.equal(groupOf([['rustc-O0', run(lines, 'time')], ['O1', run(lines)]]), 'front-end');
  assert.equal(groupOf([['rustc-O0', run('1\n', 'time')], ['O1', run('1\n', 'time')]]), undefined);
  // The stack is full sooner if the frames are larger.
  const full = (output: string): Run => run(output, '133', 'fatal: the stack overflowed\n');
  assert.equal(groupOf([['O1', full('1\n2\n')], ['O3', full('1\n2\n3\n')]]), undefined);
  assert.equal(groupOf([['O1', full('1\n2\n')], ['O3', full('1\n3\n')]]), 'ours');
  assert.equal(groupOf([['O1', full(lines)], ['O3', run(`${lines}line\n`, 'output')]]), undefined);
  assert.equal(groupOf([['O1', full('1\n')], ['O3', run(lines, 'output')]]), 'ours');
  assert.equal(groupOf([['O1', full('1\n')], ['O3', run('1\n')]]), 'ours');
});

test('results that are cut off are an error', () => {
  const results = Buffer.from('101 0 4 2\na\nb\nxy102 time 0 0\n');
  assert.deepEqual([...readRuns(results)], [[101, run('a\nb\n', '0', 'xy')], [102, run('', 'time')]]);
  for (const size of [3, 10, 14]) assert.throws(() => readRuns(results.subarray(0, size)), /are cut off/, String(size));
});

test('statements get lines of their own, and each part that can go is found once', () => {
  assert.deepEqual(splitStatements(['let a = "; {"; if a { b(); } c()', 'x; // y; z']), ['let a = "; {";', ' if a {', ' b();', '} c()', 'x; // y; z']);
  const lines = ['mod part1 {', 'fn f() {', 'g();', '}', '}', 'mod case1 {', ' pub fn run() {', 'h();', '}', '}'];
  assert.deepEqual(removalsOf(lines), [[1, 2, 3], [1, 3], [2], [7]]);
});

const ENTRY: Entry = {
  id: 'dropped-later', group: 'front-end', known: 'new', what: 'w', rule: 'r', example: { source: 's', rustc: 'a', rustcRelease: 'a', ours: 'b' },
  programs: {}, signs: { source: [/let \[/, /drop/], expected: /^$/, actual: /^drop #\d+$/ },
};
const NUMBERS: Entry = { ...ENTRY, id: 'os-error-numbers', signs: undefined };

test('an entry fits only if all of its signs do', () => {
  const found = (source: string, group: Entry['group'], expected: string[], actual: string[]): string | undefined => classify({ group, source, hunk: { expected, actual } }, [ENTRY])?.id;
  assert.equal(found('let [a] = drop', 'front-end', [], ['drop #3']), 'dropped-later');
  assert.equal(found('let (a) = drop', 'front-end', [], ['drop #3']), undefined);
  assert.equal(found('let [a] = drop', 'rustc-levels', [], ['drop #3']), undefined);
  assert.equal(found('let [a] = drop', 'front-end', ['x'], ['drop #3']), undefined);
  assert.equal(found('let [a] = drop', 'front-end', [], ['clone #3']), undefined);
  // Nobody has seen all lines that differ.
  assert.equal(classify({ group: 'front-end', source: 'let [a] = drop', hunk: { expected: [], actual: ['drop #3'], whole: '0' } }, [ENTRY]), undefined);
  // One without signs fits no case.
  assert.equal(classify({ group: 'front-end', source: 'fs::read', hunk: { expected: ['Some(63)'], actual: ['Some(36)'] } }, [NUMBERS]), undefined);
});

test('the numbers of errors are known by themselves if they are of the same error', () => {
  const isKnown = (expected: string[], actual: string[], group: Entry['group'] = 'front-end'): boolean => classifyAlone({ group, hunk: { expected, actual } }, [ENTRY, NUMBERS]) === NUMBERS;
  assert.ok(isKnown(['Err("invalid filenameSome(63)"): usize'], ['Err("invalid filenameSome(36)"): usize']));
  assert.ok(isKnown(['Too many levels (os error 62) Os { code: 62, kind: A }'], ['Too many levels (os error 40) Os { code: 40, kind: A }']));
  assert.ok(!isKnown(['Some(63)'], ['Some(40)']));
  assert.ok(!isKnown(['Some(63): u8'], ['Some(36): u16']));
  // The generator prints only the number for the one of Linux that says that links go in a circle.
  assert.ok(isKnown(['Err("filesystem loop Some(62)Too many (os error 62) message: \\"Too many\\" }"): Result<(), String>'], ['Err("40"): Result<(), String>']));
  assert.ok(!isKnown(['Err("filesystem loop Some(62)"): Result<(), String>'], ['Err("40"): Result<u8, String>']));
  assert.ok(!isKnown(['Err("not foundSome(2)"): Result<(), String>'], ['Err("40"): Result<(), String>']));
  // The text of the same error may be another one.
  const busy = (text: string, kind = 'ResourceBusy'): string => `Err("busySome(16)${text} (os error 16) Os { code: 16, kind: ${kind}, message: \\"${text}\\" }"): u8`;
  assert.ok(isKnown([busy('Resource busy')], [busy('Device or resource busy')]));
  assert.ok(!isKnown([busy('Resource busy')], [busy('Device or resource busy', 'Deadlock')]));
  // An error that is made of a number is another one on each system, but for the first numbers.
  assert.ok(isKnown(['Err("in progressSome(36)"): Result<(), String>'], ['Err("invalid filenameSome(36)"): Result<(), String>']));
  assert.ok(isKnown(['Err("DeadlockSome(11)"): u8'], ['Err("WouldBlockSome(11)"): u8']));
  assert.ok(!isKnown(['Err("not foundSome(2)"): u8'], ['Err("brokenSome(2)"): u8']));
  assert.ok(!isKnown(['Err("permission deniedSome(1)"): u8'], ['Err("is a directorySome(21)"): u8']));
  // Numbers that no error stands before are none.
  assert.ok(!isKnown(['63: usize'], ['36: usize']));
  assert.ok(!isKnown(['len 35'], ['len 11']));
  assert.ok(!isKnown(['Some(63)'], ['Some(36)']));
  assert.ok(!isKnown(['Ok(Some(63)): Result<Option<u8>, String>'], ['Ok(Some(36)): Result<Option<u8>, String>']));
  assert.ok(!isKnown(['Exit { code: 63 }'], ['Exit { code: 36 }']));
  assert.ok(!isKnown([], []));
  const [expected, actual] = [['(os error 63)'], ['(os error 36)']];
  assert.ok(isKnown(expected, actual));
  assert.ok(!isKnown(expected, actual, 'rustc-levels'));
  assert.equal(classifyAlone({ group: 'front-end', hunk: { expected, actual } }, [ENTRY]), undefined);
  assert.equal(classifyAlone({ group: 'front-end', hunk: { expected, actual, whole: '0' } }, [NUMBERS]), undefined);
});

test('an official program is known only by entries that have the digest of all its lines', () => {
  const differs = (label: string, hunks: Difference['hunks'], group: Entry['group'] = 'front-end'): DialectVerdict => ({ label, result: 'different', difference: { group, between: ['rustc-O0', 'O1'], hunks }, errors: { O1: 'said' } });
  const [drop, number] = [{ expected: [], actual: ['drop #1'] }, { expected: ['Some(63)'], actual: ['Some(36)'] }];
  const digest = (hunks: Difference['hunks'], group: Entry['group'] = 'front-end'): string => digestOf({ group, between: ['rustc-O0', 'O1'], hunks });
  const entries: Entry[] = [{ ...ENTRY, programs: { '//tests:drops': digest([drop]), '//tests:both': digest([drop, number]) } }, { ...NUMBERS, programs: { '//tests:both': digest([drop, number]) } }];
  const judge = (...verdicts: DialectVerdict[]): string => {
    const { lines, outcome } = summarizeOfficial({ programs: [], crates: {}, leftOut: { '//tests:net': 'it needs loopback' } }, verdicts, entries);
    assert.ok(lines.includes('not run: //tests:net, since it needs loopback'));
    return `${outcome.result} ${outcome.counts['unknown']}`;
  };
  const [drops, both] = [differs('//tests:drops', [drop]), differs('//tests:both', [drop, number])];
  assert.equal(judge(drops, both), 'pass 0');
  assert.equal(judge(drops, both, { label: '//tests:x', result: 'same', isStopped: false }, { label: '//tests:y', result: 'refused', why: 'no `z`' }), 'pass 0');
  const { lines, outcome } = summarizeOfficial({ programs: [], crates: {}, leftOut: {} }, [{ label: '//tests:x', result: 'same', isStopped: true }], []);
  assert.equal(outcome.counts['stopped'], 1);
  assert.ok(lines.includes('not compared to its end, since it has too much of something: //tests:x'));
  assert.equal(judge(drops, both, differs('//tests:x', [drop])), 'fail 1');
  // It has another line, is of another group, is no longer different, or is gone.
  assert.equal(judge(drops, differs('//tests:both', [drop, number, number])), 'fail 1');
  assert.equal(judge(differs('//tests:drops', [number]), both), 'fail 1');
  assert.equal(judge(differs('//tests:drops', [drop], 'ours'), both), 'fail 1');
  assert.equal(judge({ label: '//tests:drops', result: 'same', isStopped: false }, both), 'fail 1');
  assert.equal(judge(both), 'fail 1');
  // One that is different from run to run may be anything but wrong by our own code.
  entries.push({ ...ENTRY, id: 'addresses', programs: { '//tests:heap': UNSETTLED } });
  assert.equal(judge(drops, both, differs('//tests:heap', [drop])), 'pass 0');
  assert.equal(judge(drops, both, differs('//tests:heap', [number], 'rustc-levels')), 'pass 0');
  assert.equal(judge(drops, both, { label: '//tests:heap', result: 'same', isStopped: false }), 'pass 0');
  assert.equal(judge(drops, both, differs('//tests:heap', [drop], 'ours')), 'fail 1');
  assert.equal(judge(drops, both, { label: '//tests:heap', result: 'refused', why: 'no' }), 'fail 1');
});

test('what is known is complete, and is never a wrong result of our own code', () => {
  assert.ok(readEntries().length > 0);
  const file = join(work, 'differences.json');
  const good = { id: 'a', group: 'front-end', known: 'new', what: 'w', rule: 'r', example: { source: 's', rustc: 'x', ours: 'y' }, signs: { source: ['s'], expected: '^x$', actual: '^y$' } };
  const read = (...entries: object[]): Entry[] => {
    writeFileSync(file, JSON.stringify(entries));
    return readEntries(file);
  };
  assert.equal(read(good).length, 1);
  assert.throws(() => read(good, good), /two entries a/);
  assert.throws(() => read({ ...good, group: 'ours' }), /has no group that can be known/);
  for (const field of ['id', 'known', 'what', 'rule']) assert.throws(() => read({ ...good, [field]: '' }), new RegExp(`needs a text "${field}"`), field);
  assert.throws(() => read({ ...good, example: { source: 's', rustc: 'x' } }), /needs a text "ours"/);
  assert.throws(() => read({ ...good, signs: { ...good.signs, source: [] } }), /needs a list "source"/);
  assert.throws(() => read({ ...good, programs: ['//tests:a'] }), /must have a digest for each label/);
  // The one that is known by its lines has no signs, since any that it had would fit other lines too.
  assert.throws(() => read({ ...good, id: 'os-error-numbers' }), /unless its lines tell all/);
  assert.equal(read({ ...good, id: 'os-error-numbers', signs: undefined })[0]?.signs, undefined);
  assert.deepEqual([read(good)[0]?.example.rustcRelease, read({ ...good, example: { ...good.example, rustcRelease: 'z' } })[0]?.example.rustcRelease], ['x', 'z']);
});

test('the result fails with a difference that is not known, and with a case that is not built', () => {
  const lines = ['mod part1 {', '}'];
  const verdict = (differences: Verdict['differences'], unbuilt: Verdict['unbuilt'] = []): Verdict => ({ topic: 'order', seed: 1, cases: 100, compared: 98, interpreted: 97, panicked: 1, stopped: 3, lines: 200, byRustc: 30, byRattle: 2, messages: ['no `x`', 'no `y`'], unbuilt, differences });
  const reduced = (source: string) => (goal: Verdict['differences'][number]) => ({ group: goal.group, hunk: goal.hunk, source });
  const known = { id: 5, group: 'front-end' as const, hunk: { expected: [], actual: ['drop #3'] }, lines, isInterpreted: true };
  const good = summarize([verdict([known])], reduced('let [a]; drop'), [ENTRY]);
  assert.deepEqual(good.outcome, { result: 'pass', counts: { programs: 1, cases: 100, compared: 98, differences: 1, unknown: 0 } });
  assert.ok(good.lines.includes('order: dropped-later 1'), good.lines.join('\n'));
  assert.ok(good.lines.some((line) => /^order +1 +100 +98 +97 +1 +3 +15\.0% +1\.0% +1$/.test(line)), good.lines.join('\n'));
  assert.ok(good.lines.includes('  2 no `..`'));
  const bad = summarize([verdict([known])], reduced('nothing'), [ENTRY]);
  assert.equal(bad.outcome.result === 'fail' && bad.outcome.reason, '1 differences or refusals are not known, the first in order 1, case 5: front-end');
  assert.equal(summarize([verdict([], [{ id: 7, why: 'in `app::case7::run`: no', source: 'x' }])], reduced(''), [ENTRY]).outcome.result, 'fail');
  // The official compiler says so of a mistake of its own. That is no limit of the dialect.
  const mistaken = summarize([{ ...verdict([]), messages: ['no `x`', "compiler bug: an item mentions something that wasn't resolved"] }], reduced(''), [ENTRY]);
  assert.match(mistaken.outcome.result === 'fail' ? mistaken.outcome.reason : '', /^1 .* in order 1: our compiler says "compiler bug: /);
});

test('each case runs in a new folder and within limits', async () => {
  const parts = join(import.meta.dirname, '../source/parts');
  const flags = ['-Wall', '-Wextra', '-Werror', '-Wno-infinite-recursion'];
  const { objects } = await compileC([join(parts, 'cases.c'), join(parts, 'end.c'), join(import.meta.dirname, 'lib/source-programs.c')], flags, join(work, 'objects'));
  const [runner = '', ...program] = objects;
  await linkProgram({ name: 'cases', inputs: [runner], level: 'O2', out: join(work, 'cases') });
  await linkProgram({ name: 'program', inputs: program, level: 'O2', out: join(work, 'program') });
  const ids = Array.from({ length: 11 }, (_, index) => index + 1);
  await runMeasured(join(work, 'cases'), [join(work, 'results'), join(work, 'files'), '2', join(work, 'program'), ...ids.map(String)]);
  const runs = readRuns(readFileSync(join(work, 'results')));
  assert.deepEqual(runs.get(1), run('one\ntwo\n', '7', 'said'));
  // What the case before has written is gone.
  assert.deepEqual([runs.get(2), runs.get(3)], [run('1'), run('1')]);
  // SIGILL is 4, SIGTRAP is 5 and SIGABRT is 6.
  assert.deepEqual([4, 5, 6, 7, 8, 9, 10].map((id) => runs.get(id)?.ended), ['132', '133', '134', 'time', 'output', 'memory', 'threads']);
  assert.equal(linesOf(runs.get(4) ?? run(''), 'O1').at(-1), 'a panic');
  // 100 threads are not too many if each has ended before the next.
  assert.deepEqual(runs.get(11), run('100'));
});
