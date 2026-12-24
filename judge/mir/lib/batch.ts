/* Judges the programs of some seeds. It is a process of its own, so that many of them can run side by side. */
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { REPOSITORY } from '../../lib/steps.ts';
import type { Counts, Outcome } from '../../lib/result.ts';
import { agrees, readAnswers } from './answers.ts';
import { judgePrograms, type Problem, type Way } from './programs.ts';
import { countSeeds, generateSeeds, type Range } from './seeds.ts';
import type { Tools } from './tools.ts';

/** What to judge. */
export interface BatchRequest {
  readonly tools: Tools;
  readonly seeds: Range;
  readonly ways: readonly Way[];
  /** How many programs of clang and threads of the linker run at once */
  readonly jobs: number;
}

/** The start of each line that tells of a problem. */
export const PROBLEM = 'problem: ';

/** Says what is wrong with the program of a seed. */
export function describeProblem({ name, way, kind, what }: Problem): string {
  return `seed ${name}${way === undefined ? '' : ` as ${way}`} is ${kind}: ${what.replaceAll('\n', ' | ')}`;
}

/** Compares what the interpreter here says of each seed with the answer of the official compiler, and counts those that have one. */
export function checkAnswers({ first, last }: Range, folder: string, failed: ReadonlySet<string>, answers: Buffer): { readonly problems: Problem[]; readonly count: number } {
  const problems: Problem[] = [];
  let count = 0;
  for (let seed = first; seed <= last; seed++) {
    const name = String(seed);
    if (failed.has(name)) continue;
    const isSame = agrees(answers, seed, readFileSync(join(folder, `${name}.expected`)));
    if (isSame !== undefined) count++;
    if (isSame === false) problems.push({ name, way: undefined, kind: 'wrong', what: 'the interpreter that was compiled here says something else than the official compiler' });
  }
  return { problems, count };
}

/** Makes, compiles and runs the program of each seed, and prints what is wrong. Gives how much was done. */
export async function judgeSeeds({ tools, seeds, ways, jobs }: BatchRequest): Promise<Outcome> {
  const parent = join(REPOSITORY, 'build/mir/work');
  mkdirSync(parent, { recursive: true });
  const work = mkdtempSync(join(parent, 'seeds-'));
  try {
    const problems = generateSeeds(tools, seeds, work);
    const failed = new Set(problems.map(({ name }) => name));
    const answered = checkAnswers(seeds, work, failed, readAnswers());
    problems.push(...answered.problems);
    const names = Array.from({ length: countSeeds([seeds]) }, (_, index) => String(seeds.first + index)).filter((name) => !failed.has(name));
    if (names.length > 0) problems.push(...(await judgePrograms({ tools, ways, work, jobs }, { folder: work, names })));
    for (const problem of problems) console.log(`${PROBLEM}${describeProblem(problem)}`);
    const wrong = new Set(problems.map(({ name }) => name)).size;
    const counts: Counts = { programs: countSeeds([seeds]), answered: answered.count, wrong };
    const [first] = problems;
    if (first === undefined) return { result: 'pass', counts };
    return { result: 'fail', reason: `${wrong} of ${counts['programs']} programs, the first: ${describeProblem(first)}`, counts };
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}
