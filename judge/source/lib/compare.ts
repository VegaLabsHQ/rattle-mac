/* Compares what a case does in each way, and finds the lines in which the ways differ. */
import { sha256 } from '../../../chain/lib/sha256.ts';
import { WAYS, type Run, type Runs, type Way } from './runs.ts';

/** What a difference is between. `ours` is a wrong result of our translator, runtime or clang. `front-end` is one between rustc and the
 * official compiler or its library. */
export const GROUPS = ['ours', 'rustc-levels', 'unsettled', 'undefined', 'front-end'] as const;
export type Group = (typeof GROUPS)[number];

/** Lines that two runs have in place of each other. */
export interface Hunk {
  readonly expected: readonly string[];
  readonly actual: readonly string[];
  /** Only if there are too many lines to compare them one by one: a digest of all that differ. The two above then only have the first */
  readonly whole?: string;
}

/** How the runs of a case differ. */
export interface Difference {
  readonly group: Group;
  /** The two ways that the hunks are of */
  readonly between: readonly [Way, Way];
  readonly hunks: readonly Hunk[];
}

/** Whether a way is one of rustc. */
const isRustc = (way: Way): boolean => way.startsWith('rustc-');

/** What rustc's library writes before it ends a program whose stack is full, and what our runtime writes. */
const STACK = /has overflowed its stack|the stack overflowed/;

/** Says how a run ended, in the same words for both compilers. A panic ends with SIGABRT in code of rustc, and with SIGILL in ours, whose
 * programs may have both. */
export function endingOf({ ended, errors }: Run, way: Way): string {
  if (STACK.test(errors)) return 'a stack overflow';
  // The interpreter writes nothing itself. Its programs have no other reason for this status.
  if (way === 'interpret' && ended === '133') return 'a stack overflow';
  if (ended === (isRustc(way) ? '134' : '132') || (ended === '134' && errors.includes(' panicked at '))) return 'a panic';
  return `exit status ${ended}`;
}

/** What a run did, line by line, with how it ended in the last. */
export function linesOf(run: Run, way: Way): string[] {
  return [...run.output.split('\n'), endingOf(run, way)];
}

/** Whether the interpreter came to an end that a compiled program can have. */
export function isInterpreted({ ended }: Run): boolean {
  return ended !== 'time' && ended !== 'unsupported';
}

/** The most lines that are compared one by one. */
const MOST_LINES = 3000;

/** Finds the lines that differ, with as few as possible of them. If there are too many, it only gives the first. */
export function hunksOf(expected: readonly string[], actual: readonly string[]): Hunk[] {
  let start = 0;
  while (start < expected.length && start < actual.length && expected[start] === actual[start]) start += 1;
  let end = 0;
  while (end < expected.length - start && end < actual.length - start && expected.at(-1 - end) === actual.at(-1 - end)) end += 1;
  const [some, others] = [expected.slice(start, expected.length - end), actual.slice(start, actual.length - end)];
  if (some.length > MOST_LINES || others.length > MOST_LINES) {
    return [{ expected: some.slice(0, 1), actual: others.slice(0, 1), whole: sha256(JSON.stringify([some, others])).slice(0, 12) }];
  }
  return hunksBetween(some, others);
}

function hunksBetween(expected: readonly string[], actual: readonly string[]): Hunk[] {
  // The length of the longest common sequence of what follows each pair of positions.
  const common = Array.from({ length: expected.length + 1 }, () => new Uint32Array(actual.length + 1));
  const at = (i: number, j: number): number => common[i]?.[j] ?? 0;
  for (let i = expected.length - 1; i >= 0; i -= 1) {
    const row = common[i];
    if (row === undefined) continue;
    for (let j = actual.length - 1; j >= 0; j -= 1) row[j] = expected[i] === actual[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
  }
  const hunks: Hunk[] = [];
  let [i, j, from, to] = [0, 0, 0, 0];
  const finish = (): void => {
    const [some, others] = [expected.slice(from, i), actual.slice(to, j)];
    // As many lines on both sides are most often the same lines, each with a difference of its own.
    if (some.length === others.length) hunks.push(...some.map((line, index) => ({ expected: [line], actual: others.slice(index, index + 1) })));
    else hunks.push({ expected: some, actual: others });
  };
  while (i < expected.length || j < actual.length) {
    if (i < expected.length && j < actual.length && expected[i] === actual[j]) {
      finish();
      [i, j] = [i + 1, j + 1];
      [from, to] = [i, j];
    } else if (j >= actual.length || (i < expected.length && at(i + 1, j) >= at(i, j + 1))) i += 1;
    else j += 1;
  }
  finish();
  return hunks;
}

/** What a hunk looks like when it is written without its numbers, so that the same one is found in a smaller program. */
export function shapeOf({ expected, actual }: Hunk): string {
  return [expected, actual].map((lines) => lines.map((line) => line.replace(/\d+/g, '#')).join('\n')).join('\n=>\n');
}

/** Whether a run was stopped since it had too much time or output. */
const isEndless = ({ ended }: Run): boolean => ended === 'time' || ended === 'output';

/** What a program that prints without end writes at least until it is stopped, in bytes. It takes no more than a tenth of its time. */
const LEAST_ENDLESS = 1 << 16;

/** Whether two runs were stopped at different points of what may be the same output. One that has stopped to write is another. How soon
 * a function that calls itself without end fills the stack depends on the size of its frames, which is another in each way. */
function isSameSoFar(one: Run, other: Run): boolean {
  const areFull = [one, other].map(({ errors }) => STACK.test(errors));
  const shorter = Math.min(one.output.length, other.output.length);
  if (![one, other].every((run, index) => isEndless(run) || areFull[index] === true) || (shorter < LEAST_ENDLESS && areFull.includes(false))) return false;
  return one.output.slice(0, shorter) === other.output.slice(0, shorter);
}

function compare(runs: ReadonlyMap<Way, Run>, group: Group, one: Way, other: Way): Difference | undefined {
  const [first, second] = [runs.get(one), runs.get(other)];
  if (first === undefined || second === undefined) return undefined;
  const [expected, actual] = [linesOf(first, one), linesOf(second, other)];
  if (expected.join('\n') === actual.join('\n') || isSameSoFar(first, second)) return undefined;
  return { group, between: [one, other], hunks: hunksOf(expected, actual) };
}

/** Finds how the runs of one case differ, or nothing if they don't. What is wrong with our own code comes first. */
export function differenceOf(runs: ReadonlyMap<Way, Run>): Difference | undefined {
  const interpreted = runs.get('interpret');
  if (interpreted?.ended === 'undefined') return { group: 'undefined', between: ['interpret', 'O1'], hunks: [{ expected: interpreted.errors.trimEnd().split('\n').slice(0, 2), actual: [] }] };
  const own = compare(runs, 'ours', 'O1', 'O3') ?? (interpreted !== undefined && isInterpreted(interpreted) ? compare(runs, 'ours', 'interpret', 'O1') : undefined);
  return own ?? compare(runs, 'rustc-levels', 'rustc-O0', 'rustc-O3') ?? compare(runs, 'front-end', 'rustc-O0', 'O1');
}

/** Finds the cases whose runs differ. */
export function differencesOf(all: ReadonlyMap<Way, Runs>, ids: readonly number[]): Map<number, Difference> {
  const found = new Map<number, Difference>();
  for (const id of ids) {
    const own = new Map(WAYS.flatMap((way) => {
      const run = all.get(way)?.get(id);
      return run === undefined ? [] : [[way, run] as const];
    }));
    const difference = differenceOf(own);
    if (difference !== undefined) found.set(id, difference);
  }
  return found;
}
