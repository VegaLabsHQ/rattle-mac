/* Judges one random program: builds it in all ways, runs its cases, and makes those that differ small. */
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { runText } from '../../../chain/lib/run.ts';
import { differencesOf, type Difference, shapeOf } from './compare.ts';
import { type Builds, checkRust } from './compilers.ts';
import { countLines, CRATES, LANGUAGES, linesOfCase, type Program, readProgram, rootOf, SUPPORT, supportText } from './program.ts';
import { pruneAndBuild, type Unbuilt } from './prune.ts';
import type { Goal } from './reduce.ts';
import { isStopped, runAll, runCases, WAYS } from './runs.ts';
import { type Tools, WORK } from './tools.ts';

/** The topics of the official generator. */
export const TOPICS = ['captures', 'comparisons', 'constants', 'files', 'foreign', 'futures', 'inference', 'library', 'lifetimes', 'macros', 'named', 'names', 'numbers', 'objects', 'opaque', 'order', 'patterns', 'pointers', 'text', 'threads', 'values'] as const;
export type Topic = (typeof TOPICS)[number];

/** Those that the interpreter can't run, since it has no files and no foreign code. */
const NOT_INTERPRETED: readonly Topic[] = ['files', 'foreign'];

/** A program to judge. */
export interface Subject {
  readonly topic: Topic;
  readonly seed: number;
}

/** What came of a program. Each count is of all its cases or lines. */
export interface Verdict extends Subject {
  readonly cases: number;
  /** Those that both compilers accept something of, so that they ran in all ways */
  readonly compared: number;
  readonly interpreted: number;
  readonly panicked: number;
  /** Those that had too much of something in some way, and were not compared to their end */
  readonly stopped: number;
  readonly lines: number;
  readonly byRustc: number;
  readonly byRattle: number;
  /** What our compiler says of lines that rustc accepts */
  readonly messages: readonly string[];
  /** The cases that our compiler has accepted and then can't build, with their lines */
  readonly unbuilt: readonly (Unbuilt & { readonly source: string })[];
  /** The hunks of all cases that differ, one for each that looks different in a case. The lines are those of the whole case */
  readonly differences: readonly (Goal & { readonly id: number })[];
}

/** How often a program of rustc runs again to see whether what it does is settled at all. */
const AGAIN = 3;

/** Writes the official module for both languages to the folder of a program. */
function writeSupport(folder: string, tools: Tools): void {
  const official = readFileSync(tools.support, 'utf8');
  for (const language of LANGUAGES) {
    const file = join(folder, rootOf(SUPPORT, language));
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, supportText(official, language));
  }
}

/** Does something with a new folder that has the module which all cases use. */
export async function withBuilds<Result>(name: string, tools: Tools, vrc: string, action: (builds: Builds) => Promise<Result>): Promise<Result> {
  const folder = join(WORK, 'work', `${name}-${process.pid}`);
  rmSync(folder, { recursive: true, force: true });
  writeSupport(folder, tools);
  const builds: Builds = { folder, crates: CRATES, settled: [SUPPORT], toolchain: tools.toolchain, vrc, store: join(folder, 'store'), end: tools.end };
  try {
    if ((await checkRust(builds, SUPPORT)) !== undefined) throw new Error('rustc refuses the official module that all cases use');
    return await action(builds);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Finds the cases whose runs differ. If ours agree with each other, that of rustc runs again: one that doesn't even agree with itself
 * uses something that no compiler settles, such as the order of a `HashMap`. */
async function findDifferences(builds: Builds, tools: Tools, program: Program, programs: ReadonlyMap<string, string>, isInterpreted: boolean): Promise<{ readonly found: Map<number, Difference>; readonly runs: Awaited<ReturnType<typeof runAll>> }> {
  const ids = program.cases.map(({ id }) => id);
  const runs = await runAll(builds, tools, programs, ids, isInterpreted);
  const found = differencesOf(runs, ids);
  const doubtful = [...found].filter(([, { group }]) => group === 'rustc-levels' || group === 'front-end').map(([id]) => id);
  const executable = programs.get('rustc-O0');
  if (doubtful.length === 0 || executable === undefined) return { found, runs };
  for (let time = 0; time < AGAIN; time += 1) {
    const again = await runCases(builds, tools, executable, 'rustc-O0', doubtful);
    for (const id of doubtful) {
      const difference = found.get(id);
      if (difference !== undefined && again.get(id)?.output !== runs.get('rustc-O0')?.get(id)?.output) found.set(id, { ...difference, group: 'unsettled' });
    }
  }
  return { found, runs };
}

/** Judges a program. */
export function judgeProgram({ topic, seed }: Subject, tools: Tools, vrc: string): Promise<Verdict> {
  return withBuilds(`${topic}-${seed}`, tools, vrc, async (builds) => {
    const whole = readProgram(runText(tools.generate, [String(seed), topic]));
    const { program, byRustc, byRattle, messages, programs, unbuilt } = await pruneAndBuild(builds, whole, 'lines', WAYS);
    const { found, runs } = await findDifferences(builds, tools, program, programs, !NOT_INTERPRETED.includes(topic));
    const differences = program.cases.flatMap((own) => {
      const { group, hunks = [] } = found.get(own.id) ?? {};
      if (group === undefined) return [];
      return [...new Map(hunks.map((hunk) => [shapeOf(hunk), hunk])).values()].map((hunk) => ({ id: own.id, group, hunk, lines: linesOfCase(program, own), isInterpreted: !NOT_INTERPRETED.includes(topic) }));
    });
    const endings = [...(runs.get('O1')?.values() ?? [])].map(({ ended }) => ended);
    const interpreted = [...(runs.get('interpret')?.values() ?? [])].filter(({ ended }) => /^\d+$/.test(ended));
    return {
      topic, seed, cases: whole.cases.length, compared: program.cases.length, interpreted: interpreted.length, panicked: endings.filter((ended) => ended === '132').length, stopped: program.cases.filter(({ id }) => WAYS.some((way) => isStopped(way, runs.get(way)?.get(id)))).length,
      lines: countLines(whole), byRustc, byRattle, messages,
      unbuilt: unbuilt.map((one) => ({ ...one, source: whole.cases.filter(({ id }) => id === one.id).flatMap((own) => linesOfCase(whole, own)).join('\n') })),
      differences,
    };
  });
}
