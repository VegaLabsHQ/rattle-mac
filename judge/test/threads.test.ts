/* Tests of how the judge of threads reads what its programs print. The programs themselves are run by `node judge/threads/run.ts`. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkOperations, checkUpdates, type Disassembly, readDisassembly, updateProblem } from '../threads/atomics.ts';
import { type Control, neededRuns, nextWeights, pickControl, problemsOf, sumUp, weightOf } from '../threads/lib/litmus.ts';
import { readAllowed } from '../threads/lib/model.ts';
import { addCounts, allowedFor, canShow, expectedNames, readOutcomes, REORDERED, tallyOf } from '../threads/lib/outcomes.ts';
import { medianRatios, readTimes, sameBits } from '../threads/lib/split.ts';
import { readUsage, steadyProblem } from '../threads/lib/usage.ts';

// ---- What is allowed

const outcomes = (program: string): string[] => [...allowedFor(readAllowed(), program.replace('/', '/u32/'))].toSorted();

/** The official tests of the interpreter, `compiler/interpreter/tests/src/litmus.rt`, list all outcomes of these programs. Their digits
 * are in the order of the reads, and ours in the opposite one. */
test('allowed.json has what the official tests of the interpreter have', () => {
  // message_passing: 00, 17, and with atomic data 07 too
  assert.deepEqual(outcomes('plain-message/store-load/acqrel'), ['0000', '0011']);
  assert.deepEqual(outcomes('message-passing/store-load/acqrel'), ['0000', '0010', '0011']);
  // only_weak_stores_are_buffered
  assert.deepEqual(outcomes('store-buffering/store-load/acqrel'), ['0000', '0001', '0010', '0011']);
  assert.deepEqual(outcomes('store-buffering/store-load/seqcst'), ['0001', '0010', '0011']);
  // fences_flush_them
  assert.deepEqual(outcomes('fences/store-load/acqrel'), ['0001', '0010', '0011']);
  // a_failed_exchange_is_just_a_load
  assert.deepEqual(outcomes('store-buffering/swap-exchange/acqrel'), ['0000', '0001', '0010', '0011']);
  assert.deepEqual(outcomes('store-buffering/swap-exchange/seqcst'), ['0001', '0010', '0011']);
  // both_first_writes_may_win
  assert.deepEqual(outcomes('crossed-writes/store/acqrel'), ['1100', '1200', '2100', '2200']);
  assert.deepEqual(outcomes('crossed-writes/store/seqcst'), ['1200', '2100', '2200']);
  // only_weak_readers_disagree
  assert.ok(outcomes('independent-reads/store-load/acqrel').includes('0101'));
  assert.ok(!outcomes('independent-reads/store-load/seqcst').includes('0101'));
});

test('every program can go wrong, but for those whose outcomes acquire and release all allow', () => {
  const allowed = readAllowed();
  const free = [...allowed.keys()].map((key) => key.replace('/', '/u32/')).filter((name) => !canShow(allowed, name));
  assert.ok(free.every((name) => /^(store-buffering|independent-reads|crossed-writes)\/.*\/acqrel$/.test(name)), free.join(' '));
  assert.deepEqual(new Set([...allowed.keys()].map((key) => key.split('/')[0])), new Set(Object.keys(REORDERED)));
});

test('an outcome is counted by its digits, and a line that says something else is refused', () => {
  const found = readOutcomes('lock/u8/store-load/seqcst 7 0110=3 0212=4\nfences/u8/store-load/acqrel 0\n');
  assert.deepEqual([...(found.get('lock/u8/store-load/seqcst') ?? [])], [['0110', 3], ['0212', 4]]);
  assert.equal(found.get('fences/u8/store-load/acqrel')?.size, 0);
  assert.throws(() => readOutcomes('a/b/c/d 8 0110=3 0212=4'), /don't add up/);
  assert.throws(() => readOutcomes('a/b/c/d 3 0140=3'), /no count of an outcome/);
  assert.throws(() => readOutcomes('a/b/c/d 0\na/b/c/d 0'), /two lines/);
});

test('counts of several runs add up', () => {
  const sum = addCounts([readOutcomes('a/b/c/d 3 0000=1 0001=2'), readOutcomes('a/b/c/d 5 0001=5')]);
  assert.deepEqual([...(sum.get('a/b/c/d') ?? [])], [['0000', 1], ['0001', 7]]);
});

test('an outcome that the semantics does not allow is found for any width', () => {
  const allowed = new Map([['message-passing/store-load/acqrel', new Set(['0000', '0010', '0011'])]]);
  const name = 'message-passing/u16/store-load/acqrel';
  assert.deepEqual(tallyOf(allowed, name, new Map([['0000', 4], ['0011', 5]])), { runs: 9, forbidden: 0, outcomes: [] });
  assert.deepEqual(tallyOf(allowed, name, new Map([['0000', 4], ['0001', 2], ['0033', 1]])), { runs: 7, forbidden: 3, outcomes: ['0001', '0033'] });
  assert.throws(() => tallyOf(allowed, 'message-passing/u16/store-load/seqcst', new Map()), /run.ts model/);
});

test('there has to be a program for each width of what the interpreter was asked', () => {
  assert.deepEqual([...expectedNames(new Map([['fences/store-load/acqrel', new Set<string>()]]))], ['u8', 'u16', 'u32', 'u64'].map((width) => `fences/${width}/store-load/acqrel`));
  assert.equal(expectedNames(readAllowed()).size, 944);
});

// ---- Controls

test('a control counts only the outcomes that say that its threads have met', () => {
  const allowed = new Map([['write-coherence/store-load/seqcst', new Set(['0222'])], ['fences/store-load/acqrel', new Set(['0001'])]]);
  // The last value is wrong in all of these, but only the reader of the second saw one write after the other.
  const counts = new Map([['0100', 90], ['0112', 2], ['0222', 8]]);
  const name = 'write-coherence/u8/store-load/seqcst';
  assert.equal(tallyOf(allowed, name, counts, true).forbidden, 2);
  assert.equal(tallyOf(allowed, name, counts).forbidden, 92);
  assert.equal(tallyOf(allowed, 'fences/u8/store-load/acqrel', new Map([['0000', 3]]), true).forbidden, 3);
});

const control = (runs: number, forbidden: number): Control => ({ kind: 'weak', tally: { runs, forbidden, outcomes: ['0001'] } });

test('a program runs as often as its control needed, and more', () => {
  assert.equal(neededRuns(control(1000, 1)), 5000);
  assert.equal(neededRuns(control(1000, 500)), 10);
  assert.equal(weightOf(0, 1000), 10);
  assert.equal(weightOf(1000, 1000), 1);
  assert.equal(weightOf(5, 0), 1);
});

test('a program without a control that went wrong is silent, unless it can show nothing', () => {
  const allowed = new Map([['fences/store-load/acqrel', new Set(['0011'])], ['store-buffering/store-load/acqrel', new Set(['0000', '0011'])]]);
  const names = ['fences/u8/store-load/acqrel', 'fences/u16/store-load/acqrel', 'store-buffering/u8/store-load/acqrel'];
  const real = new Map(names.map((name) => [name, { runs: 200, forbidden: 0, outcomes: [] }]));
  const [store, fence] = sumUp(names, allowed, new Map([['fences/u8/store-load/acqrel', control(100, 4)]]), real);
  assert.deepEqual([store?.free, store?.silent, store?.weak], [1, 0, 0]);
  assert.deepEqual([fence?.free, fence?.silent, fence?.weak, fence?.enough, fence?.least], [0, 1, 1, 1, 8]);
});

test('a control without order counts only if it went wrong often enough to say how often', () => {
  const tally = (forbidden: number): Control['tally'] => ({ runs: 1000, forbidden, outcomes: ['0001'] });
  assert.equal(pickControl(tally(5), tally(9))?.kind, 'weak');
  assert.deepEqual(pickControl(tally(4), tally(9)), { kind: 'swapped', tally: tally(9) });
  assert.equal(pickControl(undefined, tally(1))?.kind, 'swapped');
  assert.equal(pickControl(tally(4), tally(0)), undefined);
  assert.equal(pickControl(undefined, undefined), undefined);
});

test('a program that never ran comes before all others', () => {
  const runs = new Map([['a', 0], ['b', 10], ['c', 0]]);
  assert.deepEqual([...nextWeights(['a', 'b', 'c'], (name) => runs.get(name) ?? 0, () => 1000)], [['a', 1], ['c', 1]]);
  assert.deepEqual([...nextWeights(['b'], () => 10, () => 1000)], [['b', 10]]);
});

test('a run passes only if all programs ran, and ran enough for controls that went wrong', () => {
  const allowed = new Map([['fences/store-load/acqrel', new Set(['0011'])], ['store-buffering/store-load/acqrel', new Set(['0000', '0011'])]]);
  const [one, other, free] = ['fences/u8/store-load/acqrel', 'fences/u16/store-load/acqrel', 'store-buffering/u8/store-load/acqrel'];
  const names = [one, other, free];
  const problems = (runs: readonly number[], controls: ReadonlyArray<readonly [string, Control]>, isEach: boolean, forbidden = 0): string =>
    problemsOf(names, allowed, new Map(controls), new Map(names.map((name, index) => [name, { runs: runs[index] ?? 0, forbidden: name === other ? forbidden : 0, outcomes: ['0000'] }])), isEach).join('. ');
  // Each of these controls asks for 500 runs.
  const both = [[one, control(100, 1)], [other, control(100, 1)]] as const;
  for (const isEach of [true, false]) {
    assert.equal(problems([500, 500, 1], both, isEach), '');
    assert.match(problems([500, 500, 0], both, isEach), /1 programs never ran: store-buffering/);
    assert.match(problems([499, 499, 1], both, isEach), /ran too little/);
    assert.match(problems([500, 500, 1], [], isEach), /2 of fences acqrel/);
    assert.match(problems([500, 500, 1], both, isEach, 1), /fences\/u16.* did what it may not 1 times \(0000\)/);
  }
  // One program for the shape is enough only without `isEach`.
  assert.match(problems([500, 499, 1], both, true), /ran too little.*fences\/u16/);
  assert.equal(problems([500, 499, 1], both, false), '');
  assert.match(problems([500, 500, 1], both.slice(0, 1), true), /1 of fences acqrel/);
  assert.equal(problems([500, 500, 1], both.slice(0, 1), false), '');
});

// ---- Instructions

const one = (name: string, operands: string): string | undefined => updateProblem({ name, operands });

test('an update has to acquire and release, and to keep what it found', () => {
  for (const name of ['casal', 'swpal', 'ldaddal', 'ldsetalb', 'ldumaxalh']) assert.equal(one(name, 'w1, w2, [x0]'), undefined, name);
  for (const name of ['cas', 'casa', 'swpl', 'ldadd', 'ldaddlb', 'ldseta']) assert.match(one(name, 'w1, w2, [x0]') ?? '', /both acquire and release/, name);
  assert.match(one('swpal', 'w1, wzr, [x0]') ?? '', /drops what it finds/);
  assert.match(one('ldaddal', 'x1, xzr, [x0]') ?? '', /drops what it finds/);
  assert.match(one('staddl', 'w1, [x0]') ?? '', /drops what it finds/);
  // The first register of these two is what they write.
  assert.equal(one('swpal', 'wzr, w8, [x8]'), undefined);
  assert.equal(one('casal', 'w8, wzr, [x0]'), undefined);
  assert.match(one('casal', 'wzr, w8, [x0]') ?? '', /drops what it finds/);
  assert.match(one('ldaxr', 'w1, [x0]') ?? '', /no instruction/);
  assert.equal(one('ldr', 'w1, [x0]'), undefined);
});

const HASH = '_0123456789abcdef.';

test('a function has the instructions after its address, and equal functions share them', () => {
  const code = 'program:\n(__TEXT,__text) section\n_a:\n0000000100000010\tldar\tw0, [x0]\n0000000100000014\tret\n_b:\n0000000100000018\tret\n';
  const functions = readDisassembly(code, '0000000100000010 t _a\n0000000100000010 t _c\n0000000100000018 T _b\n0000000100000018 s _data\n');
  assert.deepEqual(functions.get('_c'), [{ name: 'ldar', operands: 'w0, [x0]' }, { name: 'ret', operands: '' }]);
  assert.equal(functions.get('_a'), functions.get('_c'));
  assert.deepEqual(functions.get('_b')?.length, 1);
  assert.ok(!functions.has('_data'));
});

/** All functions of `src/atomics.rs`, as they should be, but for some. */
function operationsWith(changed: Readonly<Record<string, readonly [string, string]>>): Disassembly {
  const functions = new Map<string, { name: string; operands: string }[]>();
  for (const [width, letter] of [['u8', 'b'], ['u16', 'h'], ['u32', ''], ['u64', '']] as const) {
    for (const order of ['acqrel', 'seqcst']) {
      const all = { load: order === 'seqcst' ? 'ldar' : 'ldapr', store: 'stlr', swap: 'swpal', exchange: 'casal', add: 'ldaddal', unused_swap: 'swpal', unused_exchange: 'casal', unused_add: 'ldaddal' };
      for (const [name, instruction] of Object.entries(all)) {
        const path = `${width}::${order}::${name}`;
        const [own, operands] = changed[path] ?? [`${instruction}${letter}`, ['load', 'store'].includes(name) ? 'w1, [x0]' : 'w1, w8, [x0]'];
        functions.set(`${HASH}atomics::${path}`, [{ name: 'mov', operands: 'w8, #0x7' }, { name: own, operands }, { name: 'ret', operands: '' }]);
      }
    }
  }
  functions.set(`${HASH}atomics::fenced`, [{ name: 'stlr', operands: 'w8, [x0]' }, { name: changed['fenced']?.[0] ?? 'swpal', operands: changed['fenced']?.[1] ?? 'wzr, w8, [x8]' }, { name: 'ldapr', operands: 'w0, [x1]' }]);
  return functions;
}

test('each operation has to become the instruction for its order and width', () => {
  assert.deepEqual(checkOperations(operationsWith({})), { checked: 65, problems: [] });
  assert.deepEqual(checkOperations(operationsWith({ fenced: ['dmb', 'ish'] })).problems, []);
  const wrong: readonly (readonly [string, string, string])[] = [
    ['u32::acqrel::load', 'ldr', 'w0, [x0]'],
    // An earlier `SeqCst` store may come after this one.
    ['u64::seqcst::load', 'ldapr', 'x0, [x0]'],
    ['u8::acqrel::store', 'strb', 'w1, [x0]'],
    // This one is for another width.
    ['u16::seqcst::swap', 'swpal', 'w1, w8, [x0]'],
    ['u32::acqrel::unused_add', 'ldaddal', 'w1, wzr, [x0]'],
    ['fenced', 'swpal', 'wzr, wzr, [x8]'],
    ['fenced', 'dmb', 'ishld'],
    ['fenced', 'mov', 'w8, w8'],
  ];
  for (const [path, name, operands] of wrong) assert.equal(checkOperations(operationsWith({ [path]: [name, operands] })).problems.length, 1, `${path} ${name} ${operands}`);
  const missing = new Map([...operationsWith({})].slice(1));
  assert.match(checkOperations(missing).problems[0] ?? '', /0 functions u8::acqrel::load/);
});

test('updates of the functions of C are not ours to judge', () => {
  const add = [{ name: 'ldadd', operands: 'w1, w8, [x0]' }];
  assert.deepEqual(checkUpdates(new Map([['_rattle_spawn', add]])), { checked: 0, problems: [] });
  const { checked, problems } = checkUpdates(new Map([[`${HASH}std::sync::arc::clone`, add]]));
  assert.deepEqual([checked, problems.length], [1, 1]);
});

// ---- Long runs

interface Sampled {
  readonly busy: number;
  readonly idle?: number;
  readonly files?: number;
  readonly threads?: number;
  readonly allocated?: number;
  readonly ports?: number;
  readonly regions?: number;
}

/** The lines of a run that has done 10,000 more each time. */
const report = (samples: readonly Sampled[]): string =>
  samples
    .map(({ busy, idle = 1_500_000, files = 3, threads = 1, allocated = 14_640, ports = 11, regions = 63 }, index) => `usage ${index} ${(index + 1) * 10_000} ${busy} ${idle} ${files} ${threads} ${allocated} ${ports} ${regions}\n`)
    .join('');

test('what grows is found, and what only trembles is not', () => {
  const page = 16_384;
  const steady = Array.from({ length: 200 }, (_, index) => ({ busy: 11_000_000 + (index % 5) * page, idle: 1_500_000 + (index % 7) * page, regions: 62 + (index % 3) }));
  const problemOf = (change: (sample: Required<Pick<Sampled, 'busy' | 'idle' | 'regions'>>, index: number) => Partial<Sampled>): string => steadyProblem(readUsage(`start\n${report(steady.map((sample, index) => ({ ...sample, ...change(sample, index) })))}done 1\n`)) ?? '';
  assert.equal(problemOf(() => ({})), '');
  assert.match(problemOf(({ busy }, index) => ({ busy: busy + index * 1000 })), /memory went from/);
  assert.match(problemOf(({ busy }, index) => ({ busy: busy - index * 1000 })), /memory went from/);
  // A block of 16 bytes for each thread, and a stack for each hundredth.
  assert.match(problemOf(({ idle }, index) => ({ idle: idle + index * 10_000 * 16 })), /idle grew/);
  assert.match(problemOf(({ regions }, index) => ({ regions: regions + index * 100 })), /regions grew/);
  assert.match(problemOf((_, index) => ({ files: index < 150 ? 3 : 4 })), /files changed: 3, 4/);
  assert.match(problemOf((_, index) => ({ threads: index < 150 ? 1 : 2 })), /threads changed: 1, 2/);
  assert.match(problemOf((_, index) => ({ ports: 11 + Math.floor(index / 50) })), /ports changed/);
  assert.match(problemOf((_, index) => ({ allocated: 14_640 + (index === 199 ? 16 : 0) })), /allocated changed/);
  // What is taken once at the start isn't left by the threads.
  assert.equal(problemOf((_, index) => ({ allocated: index < 10 ? 10_000 : 14_640 })), '');
  assert.match(steadyProblem(readUsage(report(steady.slice(0, 20)))) ?? '', /too few/);
});

test('a line that lacks what macOS should have told is refused', () => {
  assert.throws(() => readUsage('usage 1 2 -1 3 4 5 6 7 8'), /didn't tell/);
  assert.throws(() => readUsage('usage 1 2 3 4'), /no line/);
});

// ---- Work that is split

/** The lines of a run whose times are all the same, with one checksum for each program but for one line. */
const lines = (time: number, digit: string, last = digit): string =>
  ['numbers', 'rows'].flatMap((program) => [1, 2, 4, 8].map((threads) => `${program} ${threads} ${time} ${(program === 'rows' && threads === 8 ? last : digit).repeat(16)}\n`)).join('');

test('one number of threads that gives other bits is found', () => {
  assert.equal(sameBits([readTimes(lines(5, 'a')), readTimes(lines(6, 'a'))]), 2);
  assert.throws(() => sameBits([readTimes(lines(5, 'a')), readTimes(lines(6, 'a', 'b'))]), /b{16} with rows 8 threads in run 2/);
  assert.throws(() => sameBits([]), /no program/);
});

test('a run has to have all programs and numbers of threads', () => {
  assert.throws(() => readTimes(lines(5, 'a').replace(/^rows 8.*\n/m, '')), /and not numbers 1, .*rows 8/);
  assert.throws(() => readTimes(lines(5, 'a').replaceAll(' 8 ', ' 1 ')), /and not/);
  assert.throws(() => readTimes('rows 8 1.5 aaaaaaaaaaaaaaaa'), /no line/);
});

test('times are compared by their medians', () => {
  const ratios = medianRatios([10, 30, 20].map((time) => readTimes(lines(time, 'a'))), [40, 10, 16].map((time) => readTimes(lines(time, 'a'))));
  assert.equal(ratios.get('rows 8'), 1.25);
});
