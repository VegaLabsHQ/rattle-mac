/* Reads and compares the runs of `src/split.rs`. */

/** What a run says of a program with some number of threads. */
export interface Timed {
  readonly nanoseconds: number;
  readonly checksum: string;
}

/** A run, by `PROGRAM THREADS`. */
export type Times = ReadonlyMap<string, Timed>;

/** What each run has to tell. */
const EXPECTED = ['numbers', 'rows'].flatMap((program) => [1, 2, 4, 8].map((threads) => `${program} ${threads}`));

/** Reads the lines `NAME THREADS NANOSECONDS CHECKSUM`. Throws unless each program ran with each number of threads. */
export function readTimes(output: string): Times {
  const times = new Map(output.trim().split('\n').map((line) => {
    const [, name = '', nanoseconds, checksum = ''] = /^(\w+ \d+) (\d+) ([0-9a-f]{16})$/.exec(line) ?? [];
    if (name === '') throw new Error(`this is no line of split.rs: ${line}`);
    return [name, { nanoseconds: Number(nanoseconds), checksum }] as const;
  }));
  if ([...times.keys()].join() !== EXPECTED.join()) throw new Error(`split.rs ran ${[...times.keys()].join(', ')}, and not ${EXPECTED.join(', ')}`);
  return times;
}

/** Throws unless a program gives the same bits with any number of threads, in every run of every build. Gives how many there are. */
export function sameBits(runs: readonly Times[]): number {
  const found = new Map<string, Map<string, string>>();
  for (const [index, run] of runs.entries()) {
    for (const [name, { checksum }] of run) {
      const [program = ''] = name.split(' ');
      const own = found.get(program) ?? new Map<string, string>();
      found.set(program, own.set(checksum, own.get(checksum) ?? `${name} threads in run ${index + 1}`));
    }
  }
  const wrong = [...found].filter(([, own]) => own.size !== 1).map(([program, own]) => `${program}: ${[...own].map(([checksum, first]) => `${checksum} with ${first}`).join(', ')}`);
  if (wrong.length > 0) throw new Error(`the bits differ. ${wrong.join('. ')}`);
  if (found.size === 0) throw new Error('no program ran');
  return found.size;
}

const medianOf = (runs: readonly Times[], name: string): number => {
  const times = runs.map((run) => run.get(name)?.nanoseconds ?? Number.NaN).toSorted((a, b) => a - b);
  return times[Math.floor(times.length / 2)] ?? Number.NaN;
};

/** The median time of each program and number of threads, as a part of that of another build. */
export function medianRatios(runs: readonly Times[], reference: readonly Times[]): Map<string, number> {
  return new Map([...(runs[0]?.keys() ?? [])].map((name) => [name, medianOf(runs, name) / medianOf(reference, name)]));
}
