/* What a long run has from time to time: memory, and all that a thread could leave behind. */

/** What a program prints of itself, in this order. */
const FIELDS = ['seconds', 'done', 'busy', 'idle', 'files', 'threads', 'allocated', 'ports', 'regions'] as const;

/** One line of that. `busy` and `idle` are its memory in bytes, while all of its threads run and while none do. `allocated` are the bytes
 * that C has allocated, and `regions` the stretches of addresses that have something. */
export type Usage = Readonly<Record<(typeof FIELDS)[number], number>>;

/** The most that the memory of the busy program may change once it has settled. */
const MOST_CHANGE = 0.01;

/** The part of the run after which it counts as settled. */
const SETTLED = 0.1;

/** The fewest samples whose means say something. */
const LEAST_SAMPLES = 60;

/** These are the same whenever no thread runs. */
const CONSTANT = ['files', 'threads', 'allocated', 'ports'] as const;

/** The most that these may grow with each thing done. Both go up and down by a few, since the heap and macOS keep some stacks and pages for
 * the next thread. The least that a thread can leave behind is a block of 16 bytes. */
const MOST_LEFT = { idle: 1, regions: 1e-4 } as const;

/** Reads the lines `usage` and a number for each field, and skips all others. */
export function readUsage(output: string): Usage[] {
  return [...output.matchAll(/^usage (.*)$/gm)].map(([line, rest = '']) => {
    const numbers = rest.split(' ').map(Number);
    if (numbers.length !== FIELDS.length || !numbers.every(Number.isInteger)) throw new Error(`this is no line of what a program has: ${line}`);
    if (numbers.slice(2).some((number) => number <= 0)) throw new Error(`macOS didn't tell what the program has: ${line}`);
    return Object.fromEntries(FIELDS.map((field, index) => [field, numbers[index] ?? 0])) as Usage;
  });
}

const mean = (numbers: readonly number[]): number => numbers.reduce((sum, number) => sum + number, 0) / numbers.length;

/** How the first and the last third of a run compare, once it has settled. */
export interface Change {
  readonly before: number;
  readonly after: number;
  /** How much was done from the middle of one to the middle of the other */
  readonly done: number;
}

export function changeOf(samples: readonly Usage[], field: (typeof FIELDS)[number]): Change {
  const all = samples.at(-1)?.done ?? 0;
  const settled = samples.filter(({ done }) => done > all * SETTLED);
  const third = Math.floor(settled.length / 3);
  const [first, last] = [settled.slice(0, third), settled.slice(-third)];
  const of = (part: readonly Usage[], own: (typeof FIELDS)[number]): number => mean(part.map((sample) => sample[own]));
  return { before: of(first, field), after: of(last, field), done: of(last, 'done') - of(first, 'done') };
}

/** Says what has grown in a run whose work is always the same. */
export function steadyProblem(samples: readonly Usage[]): string | undefined {
  const all = samples.at(-1)?.done ?? 0;
  const settled = samples.filter(({ done }) => done > all * SETTLED);
  if (settled.length < LEAST_SAMPLES) return `${settled.length} samples are too few to tell`;
  for (const field of CONSTANT) {
    const found = new Set(settled.map((sample) => sample[field]));
    if (found.size > 1) return `${field} changed: ${[...found].join(', ')}`;
  }
  const { before, after } = changeOf(samples, 'busy');
  if (Math.abs(after - before) > MOST_CHANGE * before) return `memory went from ${Math.round(before)} to ${Math.round(after)} bytes, which is more than ${100 * MOST_CHANGE}%`;
  for (const [field, most] of Object.entries(MOST_LEFT) as ['idle' | 'regions', number][]) {
    const change = changeOf(samples, field);
    const left = (change.after - change.before) / change.done;
    if (left > most) return `${field} grew by ${left} with each thread, from ${change.before} to ${change.after}`;
  }
  return undefined;
}

/** Tells a reader how much of a field there was. */
export function describeChange(samples: readonly Usage[], field: 'busy' | 'idle'): string {
  const { before, after } = changeOf(samples, field);
  return `${field}: ${(before / 1e6).toFixed(3)} MB, then ${(after / 1e6).toFixed(3)} MB (${((100 * (after - before)) / before).toFixed(2)}%)`;
}
