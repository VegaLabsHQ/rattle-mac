/* Reads what the kernels print, and compares the checksums and the times of several builds of them. */

/** One line of a run. */
export interface Line {
  readonly nanoseconds: number;
  readonly checksum: string;
}

/** What one run printed, by the names of the kernels. */
export type Run = ReadonlyMap<string, Line>;

/** The runs of each build, by its name. */
export type Runs = ReadonlyMap<string, readonly Run[]>;

/** The least time of a kernel in each of two series of runs. */
export interface Measured {
  readonly nanoseconds: number;
  /** How far the two are apart, as a part of the smaller one */
  readonly spread: number;
}

/** The times of all kernels, by kernel and then by build. */
export type Times = ReadonlyMap<string, ReadonlyMap<string, Measured>>;

/** The most that the least times of two series may differ. With more, something else ran on the computer, and the numbers say nothing. */
export const MOST_SPREAD = 0.03;

/** Reads the output of one run. Throws if a line is anything else, or if there is none. */
export function readRun(output: string): Run {
  const run = new Map<string, Line>();
  for (const line of output.trimEnd().split('\n')) {
    const [, name, nanoseconds, checksum] = /^(\w+) (\d+) ([0-9a-f]{16})$/.exec(line) ?? [];
    if (name === undefined || checksum === undefined || run.has(name)) throw new Error(`the kernels printed a line that isn't one of theirs: ${line}`);
    run.set(name, { nanoseconds: Number(nanoseconds), checksum });
  }
  return run;
}

function runsOf(runs: Runs, build: string): readonly Run[] {
  const own = runs.get(build);
  if (own === undefined || own.length === 0) throw new Error(`there is no run of ${build}`);
  return own;
}

/** Compares every run with the first one of a build that the judged compiler had no part in. Gives what differs. */
export function compareChecksums(runs: Runs, reference: string): string[] {
  const [expected] = runsOf(runs, reference);
  if (expected === undefined) return [];
  const problems = new Set<string>();
  for (const [build, all] of runs) {
    for (const run of all) {
      for (const name of new Set([...expected.keys(), ...run.keys()])) {
        const [own, other] = [run.get(name)?.checksum ?? 'nothing', expected.get(name)?.checksum ?? 'nothing'];
        if (own !== other) problems.add(`${name}: ${build} gives ${own}, and ${reference} gives ${other}`);
      }
    }
  }
  return [...problems];
}

function least(runs: readonly Run[], name: string): number {
  return Math.min(...runs.map((run) => run.get(name)?.nanoseconds ?? Number.NaN));
}

/** Sums up two series of runs. */
export function sumUp(first: Runs, second: Runs): Times {
  const times = new Map<string, Map<string, Measured>>();
  for (const [build, runs] of first) {
    const others = runsOf(second, build);
    for (const name of runs[0]?.keys() ?? []) {
      const [a, b] = [least(runs, name), least(others, name)];
      const nanoseconds = Math.min(a, b);
      const own = times.get(name) ?? new Map<string, Measured>();
      times.set(name, own.set(build, { nanoseconds, spread: Math.abs(a - b) / nanoseconds }));
    }
  }
  return times;
}

/** The times whose two series are too far apart, as `kernel (build)`. */
export function unsteady(times: Times): string[] {
  return [...times].flatMap(([name, builds]) => [...builds].filter(([, { spread }]) => !(spread <= MOST_SPREAD)).map(([build]) => `${name} (${build})`));
}

/** How many times as long a kernel takes in a build as in another. Nothing if one of the two times isn't steady. */
export function ratio(times: Times, name: string, build: string, reference: string): number | undefined {
  const [own, other] = [times.get(name)?.get(build), times.get(name)?.get(reference)];
  if (own === undefined || other === undefined) throw new Error(`${name} has no time of ${build} and ${reference}`);
  return own.spread <= MOST_SPREAD && other.spread <= MOST_SPREAD ? own.nanoseconds / other.nanoseconds : undefined;
}

/** The geometric mean of some ratios, if there are any. */
export function geometricMean(ratios: readonly number[]): number | undefined {
  if (ratios.length === 0) return undefined;
  return Math.exp(ratios.reduce((sum, one) => sum + Math.log(one), 0) / ratios.length);
}
