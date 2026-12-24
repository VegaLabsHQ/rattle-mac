/* Runs the cases of a program that was built in each way, and reads what they did. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { type Limits, runMeasured } from '../../../chain/lib/measure.ts';
import { type Builds, mainOf, RATTLE_LEVELS, runSteps, RUST_LEVELS } from './compilers.ts';
import type { Tools } from './tools.ts';

/** All ways to run a program. */
export const WAYS = [...RUST_LEVELS, ...RATTLE_LEVELS, 'interpret'] as const;
export type Way = (typeof WAYS)[number];

/** What a case did. */
export interface Run {
  /** Its exit status as a shell gives it, or a word for something else that ended it */
  readonly ended: string;
  readonly output: string;
  readonly errors: string;
}

/** What `parts/cases.c` says of a case that had too much of something. */
const STOPPED: readonly string[] = ['time', 'output', 'memory', 'threads'];

/** Whether a program was stopped since it had too much of something. The interpreter has limits of its own, which say nothing of the program. */
export const isStopped = (way: Way, run: Run | undefined): boolean => way !== 'interpret' && run !== undefined && STOPPED.includes(run.ended);

/** What the cases of a program did, by their numbers. */
export type Runs = ReadonlyMap<number, Run>;

/** The most seconds of the processor for a case. All that end need far less than one. */
const SECONDS = 5;

/** The most steps that the interpreter takes for a case. */
const STEPS = 5_000_000;

/** What the interpreter may take for a program. Cases with threads that wait for each other take the most, 1.4 GB. */
const INTERPRETER_LIMITS: Limits = { seconds: 1800, bytes: 2 * 2 ** 30 };

/** Reads what `parts/cases.c` and `interpret/src/main.rt` write. */
export function readRuns(results: Buffer): Map<number, Run> {
  const runs = new Map<number, Run>();
  for (let at = 0; at < results.length; ) {
    const end = results.indexOf('\n', at);
    const [id, ended, output, errors, more] = results.toString('latin1', at, end).split(' ');
    const [outputSize, errorsSize] = [Number(output), Number(errors)];
    if (end === -1 || ended === undefined || more !== undefined || !Number.isInteger(outputSize) || !Number.isInteger(errorsSize)) throw new Error('the results of the cases are cut off');
    const middle = end + 1 + outputSize;
    at = middle + errorsSize;
    if (at > results.length) throw new Error('the results of the cases are cut off');
    runs.set(Number(id), { ended, output: results.toString('latin1', end + 1, middle), errors: results.toString('latin1', middle, at) });
  }
  return runs;
}

/** Runs cases of an executable. */
export async function runCases({ folder }: Builds, { cases }: Tools, program: string, way: Way, ids: readonly number[]): Promise<Runs> {
  const results = join(folder, `${way}.results`);
  await runMeasured(cases, [results, join(folder, `${way}-files`), String(SECONDS), program, ...ids.map(String)]);
  return readRuns(readFileSync(results));
}

/** Has the official interpreter run cases of the program, from the MIR that our compiler writes for its crates. */
export async function interpretCases(builds: Builds, { interpret, library }: Tools, ids: readonly number[], seed: number): Promise<Runs> {
  const mir = await runSteps(builds, 'mir');
  const results = join(builds.folder, 'interpret.results');
  await runMeasured(interpret, [mainOf(builds), String(STEPS), String(seed), results, ids.join(','), ...library, ...mir], { limits: INTERPRETER_LIMITS });
  return readRuns(readFileSync(results));
}

/** Runs cases in all ways that there is a program for, and with the interpreter unless they use what that doesn't have. */
export async function runAll(builds: Builds, tools: Tools, programs: ReadonlyMap<string, string>, ids: readonly number[], isInterpreted: boolean): Promise<Map<Way, Runs>> {
  const runs = new Map<Way, Runs>();
  for (const way of WAYS) {
    const program = programs.get(way);
    if (program !== undefined) runs.set(way, await runCases(builds, tools, program, way, ids));
  }
  if (isInterpreted) runs.set('interpret', await interpretCases(builds, tools, ids, 0));
  return runs;
}
