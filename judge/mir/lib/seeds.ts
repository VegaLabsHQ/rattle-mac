/* The seeds of the official generator, and the programs that it makes of them. */
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import type { Entry } from '../../lib/ledger.ts';
import type { Problem } from './programs.ts';
import type { Tools } from './tools.ts';

/** Seeds that follow each other, with the first and the last. */
export interface Range {
  readonly first: number;
  readonly last: number;
}

/** Reads seeds as a command line has them, such as `1..500,1000001..1000200,777`. None can be there twice. */
export function parseSeeds(text: string): Range[] {
  const ranges = text.split(',').map((part) => {
    const [, from, to = from] = /^(\d+)(?:\.\.(\d+))?$/.exec(part) ?? [];
    const range = { first: Number(from), last: Number(to) };
    if (!Number.isSafeInteger(range.first) || !Number.isSafeInteger(range.last) || range.first > range.last) throw new Error(`${JSON.stringify(part)} is no seed and no range of seeds FIRST..LAST`);
    return range;
  });
  const sorted = ranges.toSorted((a, b) => a.first - b.first);
  const again = sorted.find(({ first }, index) => first <= (sorted[index - 1]?.last ?? -1));
  if (again !== undefined) throw new Error(`the seed ${again.first} is given twice`);
  return ranges;
}

/** Gives the seeds that showed a defect which was fixed since, but for those in the ranges that are given. The seed of an open
 * defect would only fail again. */
export function knownSeeds(entries: readonly Entry[], given: readonly Range[]): Range[] {
  const found = entries.filter(({ defect }) => defect.foundBy === 'mir' && defect.state === 'closed');
  const seeds = new Set(found.flatMap(({ defect }) => (/^\d+$/.test(defect.seed ?? '') ? [Number(defect.seed)] : [])));
  const others = [...seeds].filter((seed) => !given.some(({ first, last }) => first <= seed && seed <= last));
  return others.toSorted((a, b) => a - b).map((seed) => ({ first: seed, last: seed }));
}

/** Writes a range as `parseSeeds` reads it. */
export function describeRange({ first, last }: Range): string {
  return first === last ? String(first) : `${first}..${last}`;
}

/** Counts the seeds of some ranges. */
export function countSeeds(ranges: readonly Range[]): number {
  return ranges.reduce((sum, { first, last }) => sum + last - first + 1, 0);
}

/** Splits ranges into some that have at most so many seeds each. */
export function splitRanges(ranges: readonly Range[], most: number): Range[] {
  return ranges.flatMap(({ first, last }) => Array.from({ length: Math.ceil((last - first + 1) / most) }, (_, index) => ({ first: first + index * most, last: Math.min(last, first + (index + 1) * most - 1) })));
}

/** Writes the program of each seed to `SEED.mir` in a folder, and what it should do to `SEED.expected`. Gives what is wrong with the
 * seeds for which that fails. */
export function generateSeeds({ fuzz }: Tools, { first, last }: Range, folder: string): Problem[] {
  const problems: Problem[] = [];
  for (let seed = first; seed <= last; seed++) {
    const name = String(seed);
    const { status, signal, stderr, error } = spawnSync(fuzz, [name, join(folder, `${name}.mir`), join(folder, `${name}.expected`)], { encoding: 'utf8' });
    if (error !== undefined) throw error;
    if (status !== 0) problems.push({ name, way: undefined, kind: 'refused', what: `the official generator ended with ${signal ?? status}: ${stderr.trim()}` });
  }
  return problems;
}
