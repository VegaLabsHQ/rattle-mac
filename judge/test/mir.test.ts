/* Tests of the parts of the judge of programs in MIR that need no compiler. */
import assert from 'node:assert/strict';
import { hash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { IS_KEEPING, KEPT } from '../../chain/lib/kept.ts';
import { type Background, recordOf } from '../lib/background.ts';
import { type Defect, readLedger } from '../lib/ledger.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { agrees, answerOf, countAnswers, readAnswers } from '../mir/lib/answers.ts';
import { checkAnswers } from '../mir/lib/batch.ts';
import { describeLong, readLong } from '../mir/lib/long.ts';
import { FAULTS, withFault } from '../mir/lib/planted.ts';
import { differenceOf, problemOf, readRuns, runExecutable } from '../mir/lib/programs.ts';
import { countSeeds, describeRange, knownSeeds, parseSeeds, splitRanges } from '../mir/lib/seeds.ts';
import { whatIsOld } from '../mir/lib/tools.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-mir-test-'));
after(() => rmSync(work, { recursive: true }));

/** What a program prints: a number for the statement, and a value. */
function record(site: bigint, value: bigint): Buffer {
  const bytes = Buffer.alloc(16);
  bytes.writeBigUInt64LE(site, 0);
  bytes.writeBigUInt64LE(value, 8);
  return bytes;
}

test('seeds are ranges and single numbers, and are split into batches', () => {
  const ranges = parseSeeds('1..500,1000001..1000200,777');
  assert.deepEqual(ranges, [{ first: 1, last: 500 }, { first: 1_000_001, last: 1_000_200 }, { first: 777, last: 777 }]);
  assert.equal(ranges.map(describeRange).join(','), '1..500,1000001..1000200,777');
  assert.equal(countSeeds(ranges), 701);
  assert.deepEqual(splitRanges(ranges, 250).map(describeRange), ['1..250', '251..500', '1000001..1000200', '777']);
  assert.deepEqual(splitRanges(parseSeeds('1..3'), 2).map(describeRange), ['1..2', '3']);
  for (const wrong of ['', '1..', '5..1', '1-5', 'a', '1..5,', '99999999999999999']) assert.throws(() => parseSeeds(wrong), /is no seed and no range of seeds/, wrong);
  for (const [twice, seed] of [['7,7', 7], ['1..5,5', 5], ['3,1..9', 3], ['5..9,1..5', 5]] as const) assert.throws(() => parseSeeds(twice), new RegExp(`the seed ${seed} is given twice`), twice);
});

test('the known seeds are those of fixed defects that this judge has found, but for those that are given', () => {
  const defect: Defect = { seed: '12', program: null, rootCause: 'a', class: 'b', component: 'c', foundBy: 'mir', fix: null, test: 'd', severity: 1, state: 'closed' };
  const changes: Partial<Defect>[] = [{ seed: '900' }, {}, { seed: '900' }, { seed: '13', state: 'open' }, { seed: '14', foundBy: 'csig' }, { seed: null, program: 'x' }, { seed: 'f16-1' }, { seed: '15' }];
  const entries = changes.map((change, number) => ({ number, defect: { ...defect, ...change } }));
  assert.deepEqual(knownSeeds(entries, []).map(describeRange), ['12', '15', '900']);
  assert.deepEqual(knownSeeds(entries, parseSeeds('1..12,900')).map(describeRange), ['15']);
  // This one can't be compiled yet.
  const own = knownSeeds(readLedger(REPOSITORY), []).map(describeRange);
  assert.ok(own.includes('629') && !own.includes('900001'), own.join(', '));
});

test('the runs of a batch are read, also those with line ends in their output', () => {
  const output = Buffer.concat([record(10n, 0x0a0a0an), record(2n, 1n)]);
  const results = Buffer.concat([Buffer.from('7 00 0 32\n'), output, Buffer.from('7 a5 133 0\n'), Buffer.from('8 00 time 0\n')]);
  const runs = readRuns(results);
  assert.deepEqual(runs.map(({ name, stack, ended, output: { length } }) => [name, stack, ended, length]), [['7', '00', '0', 32], ['7', 'a5', '133', 0], ['8', '00', 'time', 0]]);
  assert.deepEqual(runs[0]?.output, output);
  assert.throws(() => readRuns(Buffer.from('7 00 0\n')), /are cut off/);
});

test('a difference is named by the first record that has one', () => {
  const [first, second, third] = [record(1n, 5n), record(2n, 0xffn), record(2n, 0xfen)];
  const expected = Buffer.concat([first, second, Buffer.from('0\n')]);
  const of = (ended: string, ...output: Buffer[]): string | undefined => differenceOf({ name: '7', stack: 'a5', ended, output: Buffer.concat(output) }, expected);
  assert.equal(of('0', first, second), undefined);
  assert.equal(of('0', first, third), 'with a5 in its stack, record 1 is 2: 0xfe, and not 2: 0xff');
  assert.equal(of('132', first), 'with a5 in its stack, record 1 is the end with "132", and not 2: 0xff');
  assert.equal(of('133', first, second), 'with a5 in its stack, record 2 is the end with "133", and not the end with "0"');
  assert.equal(of('0', first, second, second), 'with a5 in its stack, record 2 is 2: 0xff, and not the end with "0"');
});

test('a program is wrong if one of its two runs is, or if one is not there', () => {
  const expected = Buffer.from('0\n');
  const run = (stack: string, ended = '0'): { name: string; stack: string; ended: string; output: Buffer } => ({ name: '7', stack, ended, output: Buffer.alloc(0) });
  assert.equal(problemOf([run('00'), run('a5')], expected), undefined);
  assert.match(problemOf([run('00'), run('a5', '1')], expected) ?? '', /^with a5 in its stack, record 0 is the end with "1"/);
  assert.match(problemOf([run('00', 'time')], expected) ?? '', /^with 00 in its stack, record 0 is the end with "time"/);
  assert.equal(problemOf([run('00')], expected), 'there is no run with a5 in its stack');
  assert.equal(problemOf([run('a5')], expected), 'there is no run with 00 in its stack');
  assert.equal(problemOf([], expected), 'there is no run with 00 in its stack');
});

test('programs are not run again if the executable and the input are the same and all was right', async () => {
  const parent = mkdtempSync(join(tmpdir(), 'vega-batch-'));
  /** Runs an executable that writes how the program `a` has ended, and says whether it ran. */
  const runs = async (ended: string, input: string, { isRight = true, more = '' } = {}): Promise<boolean> => {
    const folder = mkdtempSync(join(parent, 'run-'));
    writeFileSync(join(folder, 'a.input'), input);
    const executable = join(folder, 'batch');
    writeFileSync(executable, `#!/bin/sh\n${more}\ntouch "$3/ran"; printf 'a 00 ${ended} 3\\none' > "$1"\n`, { mode: 0o755 });
    const { runs: all, keep } = await runExecutable(executable, { folder, names: ['a', 'b'] }, 60, folder);
    assert.deepEqual(all.map(({ name, ended: end, output }) => [name, end, output.toString()]), [['a', ended, 'one']]);
    if (isRight) keep();
    return existsSync(join(folder, 'ran'));
  };
  [process.env[KEPT], process.env[IS_KEEPING]] = [join(parent, 'kept'), 'yes'];
  try {
    for (const [ended, input, isRight] of [['0', 'one', true], ['0', 'wrong', false], ['time', 'one', true]] as const) assert.ok(await runs(ended, input, { isRight }));
    delete process.env[IS_KEEPING];
    assert.ok(!(await runs('0', 'one')));
    assert.ok(await runs('0', 'two'));
    assert.ok(await runs('0', 'wrong'));
    assert.ok(await runs('time', 'one'));
    assert.ok(await runs('0', 'one', { more: ': other' }));
  } finally {
    delete process.env[KEPT];
    delete process.env[IS_KEEPING];
    rmSync(parent, { recursive: true });
  }
});

test('an answer has the start of the hash of the output, and the status', () => {
  const output = Buffer.concat([record(1n, 5n), record(2n, 6n)]);
  const expected = Buffer.concat([output, Buffer.from('133\n')]);
  const answer = answerOf(expected);
  assert.equal(answer.toString('hex'), `${hash('sha256', output).slice(0, 16)}85`);
  const file = join(work, 'answers');
  writeFileSync(file, Buffer.concat([answerOf(Buffer.from('0\n')), answer]));
  const answers = readAnswers(file);
  assert.equal(countAnswers(answers), 2);
  assert.equal(agrees(answers, 2, expected), true);
  assert.equal(agrees(answers, 1, expected), false);
  assert.equal(agrees(answers, 1, Buffer.from('1\n')), false);
  assert.equal(agrees(answers, 1, Buffer.from('0\n')), true);
  // Nobody has computed those.
  for (const seed of [0, 3, 1_000_001]) assert.equal(agrees(answers, seed, expected), undefined);
  writeFileSync(file, answer.subarray(1));
  assert.throws(() => readAnswers(file), /doesn't have whole answers/);
  assert.throws(() => answerOf(Buffer.concat([output, Buffer.from('time\n')])), /something else than records/);
  assert.throws(() => readAnswers(join(work, 'nothing')), /ENOENT/);
});

test('there are answers for the first hundred thousand seeds, and the interpreter is compared with them', () => {
  assert.equal(countAnswers(readAnswers()), 100_000);
  const expected = [Buffer.from('0\n'), Buffer.from('1\n'), Buffer.concat([record(1n, 5n), Buffer.from('0\n')])];
  const folder = mkdtempSync(join(work, 'answered-'));
  expected.forEach((bytes, index) => writeFileSync(join(folder, `${index + 1}.expected`), bytes));
  const answers = Buffer.concat(expected.map(answerOf));
  const range = { first: 1, last: 3 };
  assert.deepEqual(checkAnswers(range, folder, new Set(), answers), { problems: [], count: 3 });
  writeFileSync(join(folder, '3.expected'), Buffer.concat([record(1n, 6n), Buffer.from('0\n')]));
  const { problems, count } = checkAnswers(range, folder, new Set(['2']), answers);
  assert.deepEqual([count, problems.map(({ name, kind }) => `${name} ${kind}`)], [2, ['3 wrong']]);
  // Seeds that have no answer yet are only counted as such.
  assert.deepEqual(checkAnswers(range, folder, new Set(), answers.subarray(0, 9)), { problems: [], count: 1 });
});

test('each planted fault still fits the translator', () => {
  for (const fault of FAULTS) {
    const source = readFileSync(join(REPOSITORY, fault.file), 'utf8');
    const changed = withFault(source, fault);
    assert.notEqual(changed, source);
    assert.throws(() => withFault(changed, fault), new RegExp(`the text that the fault ${fault.name} replaces is 0 times in ${fault.file}`));
  }
});

/** A run of ten seeds in batches of four, of which some have ended. */
function longRun(name: string, ended: Readonly<Record<string, readonly string[]>>): Background {
  const folder = join(work, name);
  mkdirSync(`${recordOf(folder)}.output`, { recursive: true });
  const lines = Object.entries(ended).map(([id, problems]) => {
    const programs = countSeeds(parseSeeds(id));
    writeFileSync(join(`${recordOf(folder)}.output`, `${id}.out`), ['some text', ...problems, ''].join('\n'));
    const outcome = problems.length === 0 ? { result: 'pass', counts: { programs } } : { result: 'fail', reason: `${problems.length} wrong`, counts: { programs, wrong: problems.length } };
    return JSON.stringify({ id, outcome, seconds: 1800 * programs, usage: { cpuSeconds: 900 * programs, bytes: 1e8 } });
  });
  writeFileSync(recordOf(folder), [JSON.stringify({ key: 'any' }), ...lines, ''].join('\n'));
  return { folder, commit: 'c0ffee', command: ['judge/mir/run.ts', '--seeds', '1..10', '--levels', 'O1,O3'], started: '2026-12-23T12:00:00.000Z' };
}

test('a long run passes only when all programs are done and right', () => {
  assert.deepEqual(readLong(longRun('none', {})), { result: 'fail', reason: '10 of 10 programs are left', counts: { batches: 0 } });
  assert.deepEqual(readLong(longRun('some', { '1..4': [] })), { result: 'fail', reason: '6 of 10 programs are left', counts: { programs: 4, batches: 1 } });
  assert.deepEqual(readLong(longRun('all', { '1..4': [], '9..10': [], '5..8': [] })), { result: 'pass', counts: { programs: 10, batches: 3 } });
  const wrong = { '1..4': [], '5..8': ['problem: seed 6 as O1 is wrong: x'] };
  assert.deepEqual(readLong(longRun('wrong', wrong)), { result: 'fail', reason: '1 of 2 batches did not pass. The first is 5..8: 1 wrong. 2 of 10 programs are left', counts: { programs: 8, wrong: 1, batches: 2 } });
  assert.equal(readLong(longRun('all-wrong', { ...wrong, '9..10': [] })).result, 'fail');
});

test('a long run says what is wrong, how much is left and until when that takes', () => {
  const lines = describeLong(longRun('told', { '1..4': [], '5..8': ['problem: seed 6 as O1 is wrong: x', 'problem: seed 7 as O3 is wrong: y'] }), new Date(2026, 11, 23, 22, 0));
  assert.match(lines[0] ?? '', /^--seeds 1\.\.10 --levels O1,O3, commit c0ffee, started 2026-12-2\d \d\d:00:00$/);
  assert.deepEqual(lines.slice(2), [
    '5..8 did not pass:',
    '  problem: seed 6 as O1 is wrong: x',
    '  problem: seed 7 as O3 is wrong: y',
    '8 of 10 programs are done, in 2.0 hours of processor time. 2 are left',
    'it is not running. To go on: node judge/mir/run.ts --resume',
    // Half an hour for each, and ten batches at once.
    'that takes about 0.1 hours if nothing pauses it, until 2026-12-23 22:06',
  ]);
  const done = describeLong(longRun('done', { '1..8': [], '9..10': [] }), new Date());
  assert.deepEqual(done.slice(2), ['10 of 10 programs are done, in 2.5 hours of processor time. 0 are left']);
});

test('tools that are kept stay whatever the translator is, and get the runtime of now', () => {
  assert.equal(whatIsOld(undefined, undefined, 'runtime', 'all'), 'all');
  assert.equal(whatIsOld(undefined, 'older', 'runtime', 'all'), 'all');
  assert.equal(whatIsOld(undefined, 'all', 'runtime', 'all'), 'nothing');
  // `judge/faults` plants a fault, and what judges must not have it. What is judged must.
  assert.equal(whatIsOld('runtime', 'older', 'runtime', 'all'), 'nothing');
  assert.equal(whatIsOld('older', 'all', 'runtime', 'all'), 'runtime');
});
