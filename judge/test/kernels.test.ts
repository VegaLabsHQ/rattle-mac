/* Tests of how the runs of the kernels are read and compared. The kernels themselves are run by `node judge/kernels/run.ts`. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { compareChecksums, geometricMean, ratio, readRun, type Run, sumUp, unsteady } from '../kernels/times.ts';

const checksum = (digit: string): string => digit.repeat(16);

/** A run with a time in nanoseconds for each kernel. */
function runWith(times: Readonly<Record<string, number>>, digit = 'a'): Run {
  return readRun(Object.entries(times).map(([name, nanoseconds]) => `${name} ${nanoseconds} ${checksum(digit)}\n`).join(''));
}

test('a run has the time and the checksum of each kernel', () => {
  assert.deepEqual([...readRun(`sort 120 ${checksum('0')}\ndyn 7 ${checksum('f')}\n`)], [
    ['sort', { nanoseconds: 120, checksum: checksum('0') }],
    ['dyn', { nanoseconds: 7, checksum: checksum('f') }],
  ]);
});

test('an output with any other line is refused', () => {
  for (const output of ['', 'sort 120\n', `sort 1.5 ${checksum('0')}`, `sort 120 ${checksum('0')} more`, 'sort 120 0', `sort 1 ${checksum('0')}\nsort 1 ${checksum('0')}`]) {
    assert.throws(() => readRun(output), /isn't one of theirs/, output);
  }
});

test('each checksum that differs from the reference is told once, with the kernel and the build', () => {
  const good = runWith({ sort: 1, dyn: 1 });
  const bad = new Map([...good, ['dyn', { nanoseconds: 1, checksum: checksum('b') }]]);
  assert.deepEqual(compareChecksums(new Map([['rustc', [good, good]], ['ours', [good]]]), 'rustc'), []);
  assert.deepEqual(compareChecksums(new Map([['rustc', [good]], ['ours', [good, bad, bad]]]), 'rustc'), [`dyn: ours gives ${checksum('b')}, and rustc gives ${checksum('a')}`]);
  // The reference itself has to give the same each time too.
  assert.equal(compareChecksums(new Map([['rustc', [good, bad]]]), 'rustc').length, 1);
});

test('a kernel that only one build has is a difference', () => {
  const [both, one] = [runWith({ sort: 1, dyn: 1 }), runWith({ sort: 1 })];
  assert.deepEqual(compareChecksums(new Map([['rustc', [both]], ['ours', [one]]]), 'rustc'), [`dyn: ours gives nothing, and rustc gives ${checksum('a')}`]);
  assert.deepEqual(compareChecksums(new Map([['rustc', [one]], ['ours', [both]]]), 'rustc'), [`dyn: ours gives ${checksum('a')}, and rustc gives nothing`]);
});

test('without a run of the reference, nothing can be compared', () => {
  assert.throws(() => compareChecksums(new Map([['ours', [runWith({ sort: 1 })]]]), 'rustc'), /no run of rustc/);
  assert.throws(() => compareChecksums(new Map([['rustc', []]]), 'rustc'), /no run of rustc/);
});

test('the time of a kernel is the least of both series, and the spread is how far their least ones are apart', () => {
  const first = new Map([['rustc', [runWith({ sort: 130 }), runWith({ sort: 100 })]]]);
  const second = new Map([['rustc', [runWith({ sort: 102 }), runWith({ sort: 180 })]]]);
  assert.deepEqual(sumUp(first, second).get('sort')?.get('rustc'), { nanoseconds: 100, spread: 0.02 });
  assert.deepEqual(sumUp(second, first).get('sort')?.get('rustc'), { nanoseconds: 100, spread: 0.02 });
});

test('a time that is not steady has no ratio', () => {
  const series = (rustc: number, ours: number): Map<string, Run[]> => new Map([['rustc', [runWith({ sort: rustc, dyn: 100 })]], ['ours', [runWith({ sort: ours, dyn: 150 })]]]);
  const steady = sumUp(series(100, 200), series(103, 200));
  assert.deepEqual(unsteady(steady), []);
  assert.equal(ratio(steady, 'sort', 'ours', 'rustc'), 2);
  for (const times of [sumUp(series(100, 200), series(104, 200)), sumUp(series(100, 208), series(100, 200))]) {
    assert.equal(unsteady(times).length, 1);
    assert.equal(ratio(times, 'sort', 'ours', 'rustc'), undefined);
    assert.equal(ratio(times, 'dyn', 'ours', 'rustc'), 1.5);
  }
});

test('the mean of twice and half as long is 1, and there is none of nothing', () => {
  assert.equal(geometricMean([2, 0.5]), 1);
  assert.equal(geometricMean([]), undefined);
});
