/* Judges rows of the table: compiles the program of some rows in every way, and compares what it prints with what three others say. */
import { execFile } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { inParallel } from '../../../chain/lib/measure.ts';
import { readPins } from '../../../pins/pins.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { type Problem, judgePrograms, type Run, STACKS, type Way } from '../../mir/lib/programs.ts';
import { ensureProgram, ensureTools, type Tools } from '../../mir/lib/tools.ts';
import { type CaseCounts, ensureTwin, readCounts } from '../twin.ts';
import { INTERPRETED, type Part, type Place, placeOf, readAnswers, readPairs, type Records, readRecords } from './records.ts';

export const runProgram = promisify(execFile);

/** The program that makes the table, whose crate is ours and uses the official ones. */
export const ROWS = { name: 'rows', root: 'judge/ops/rows/src/main.rt', dependencies: ['core', 'base', 'interpreter', 'layout', 'limits', 'mir', 'std', 'test_programs', 'x64_backend'] };

export const WORK = join(REPOSITORY, 'build/ops');

/** How many rows are in one program, which are few enough that all groups take about as long. */
const ROWS_AT_ONCE = 100;

/** A number that has no factor in common with the count of rows, so that rows next to each other, which take long together, go to
 * different programs. */
const STEP = 7919;

/** The most seconds that a program may run. One that goes through every `f32` needs half a minute, but much longer when others want the computer too. */
const SECONDS = 3600;

/** The table and the programs that know it. */
export interface Table {
  readonly tools: Tools;
  /** The path of the program that makes programs of rows */
  readonly rows: string;
  /** The path of the program in C that computes the same */
  readonly twin: string;
  readonly names: readonly string[];
  readonly answers: Records;
}

/** Builds all programs that aren't there. */
export async function openTable(): Promise<Table> {
  const tools = await ensureTools();
  const rows = await ensureProgram(ROWS);
  const names = (await runProgram(rows, ['list'])).stdout.trimEnd().split('\n');
  const fingerprint = (await runProgram(rows, ['fingerprint'])).stdout.trimEnd();
  return { tools, rows, twin: await ensureTwin(names, join(WORK, 'twin')), names, answers: readAnswers(fingerprint, readPins().compiler.sha256) };
}

/** Does something with a new folder, and removes that. */
export async function inWork<Result>(action: (folder: string) => Promise<Result>): Promise<Result> {
  mkdirSync(join(WORK, 'work'), { recursive: true });
  const folder = mkdtempSync(join(WORK, 'work/rows-'));
  try {
    return await action(folder);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Cases for which a program gives something else than it should. */
export interface Mismatch extends Place {
  /** The way in which the program was compiled, or who else says something else than `twin.c` */
  readonly source: Way | 'interpreter' | 'x86-64';
}

/** What came out for some rows. */
export interface Findings {
  readonly mismatches: readonly Mismatch[];
  /** What is wrong beside single results, such as a program that wasn't compiled or that ended too early */
  readonly problems: readonly string[];
  readonly counts: CaseCounts;
  /** The numbers of all records, and how many of those the interpreter and the official compiler gave too */
  readonly records: readonly bigint[];
  readonly interpreted: number;
  readonly answered: number;
}

/** What to judge. */
export interface Selection {
  readonly numbers: readonly number[];
  readonly parts: readonly Part[];
  readonly ways: readonly Way[];
}

function describePlace(names: readonly string[], record: bigint): string {
  const { row, part, chunk } = placeOf(record);
  return `${names[row]} (row ${row}, ${part} ${chunk})`;
}

/** Compares the two runs of a program with the records that it should print. */
export function examineRuns(names: readonly string[], right: Records, runs: readonly Run[], source: Way): Pick<Findings, 'mismatches' | 'problems'> {
  const mismatches = new Map<bigint, Mismatch>();
  const problems: string[] = [];
  for (const stack of STACKS) {
    const run = runs.find((one) => one.stack === stack);
    const found = run === undefined ? [] : readPairs(run.output.subarray(0, run.output.length - (run.output.length % 16)));
    for (const [record, hash] of found) if (right.get(record) !== hash) mismatches.set(record, { ...placeOf(record), source });
    const printed = new Set(found.map(([record]) => record));
    const missing = [...right.keys()].find((record) => !printed.has(record));
    if (run?.ended !== '0' || missing !== undefined) {
      problems.push(`as ${source}, with ${stack} in its stack, a program ended with ${run?.ended ?? 'nothing'}, ${missing === undefined ? 'after all records' : `and the first record that it lacks is of ${describePlace(names, missing)}`}`);
    }
  }
  return { mismatches: [...mismatches.values()], problems };
}

/** Compares the records of someone else with those of the twin, for as many as there are. */
export function compareRecords(source: Mismatch['source'], right: Records, others: Records): { readonly mismatches: Mismatch[]; readonly count: number } {
  const shared = [...right].filter(([record]) => others.has(record));
  return { mismatches: shared.filter(([record, hash]) => others.get(record) !== hash).map(([record]) => ({ ...placeOf(record), source })), count: shared.length };
}

export function describeProblem({ kind, way, what }: Problem): string {
  return `${way === undefined ? '' : `as ${way}, `}a program is ${kind}: ${what}`;
}

/** Judges the program of some rows. */
function judgeGroup({ tools, rows, twin, names, answers }: Table, { numbers, parts, ways }: Selection): Promise<Findings> {
  return inWork(async (folder) => {
    const [name, base] = ['table', join(folder, 'table')];
    await runProgram(rows, ['make', base, parts.join(','), numbers.join(',')]);
    const counts = readCounts((await runProgram(twin, [`${base}.plan`, `${base}.twin`])).stdout);
    const right = readRecords(readFileSync(`${base}.twin`));
    const interpreted = compareRecords('interpreter', right, readRecords(readFileSync(`${base}.expected`)));
    const answered = compareRecords('x86-64', right, answers);
    const mismatches = [...interpreted.mismatches, ...answered.mismatches];
    const problems: string[] = [];
    // Nothing else would notice that one of the three is silent.
    const wanted = [...right.keys()].filter((record) => INTERPRETED.includes(placeOf(record).part)).length;
    if (interpreted.count !== wanted) problems.push(`the interpreter gave ${interpreted.count} of ${wanted} records`);
    if (answered.count !== right.size) problems.push(`the official compiler gave ${answered.count} of ${right.size} records`);
    if (right.size > 0) {
      renameSync(`${base}.program`, `${base}.mir`);
      const examine = (_name: string, runs: readonly Run[], way: Way): readonly string[] => {
        const own = examineRuns(names, right, runs, way);
        mismatches.push(...own.mismatches);
        return own.problems;
      };
      problems.push(...(await judgePrograms({ tools, ways, work: folder, jobs: 1, seconds: SECONDS, examine }, { folder, names: [name] })).map(describeProblem));
    }
    return { mismatches, problems, counts, records: [...right.keys()], interpreted: interpreted.count, answered: answered.count };
  });
}

/** Splits rows into the groups that go into one program each. */
export function groupsOf(numbers: readonly number[], most: number): number[][] {
  const count = Math.ceil(numbers.length / most);
  const groups = Array.from({ length: count }, (): number[] => []);
  for (const place of numbers.keys()) groups[place % count]?.push(numbers[(place * STEP) % numbers.length] ?? 0);
  return groups;
}

function sum(all: readonly Findings[], pick: (findings: Findings) => number): number {
  return all.reduce((total, findings) => total + pick(findings), 0);
}

/** Gives the records of the official compiler that are about these rows and parts, but that no program here has given. */
export function missingRecords(answers: Records, { numbers, parts }: Pick<Selection, 'numbers' | 'parts'>, records: readonly bigint[]): bigint[] {
  const [own, chosen] = [new Set(records), new Set(numbers)];
  return [...answers.keys()].filter((record) => {
    const { row, part } = placeOf(record);
    return chosen.has(row) && parts.includes(part) && !own.has(record);
  });
}

/** Judges rows, many programs at once. */
export async function judgeTable(table: Table, { numbers, parts, ways }: Selection, jobs: number): Promise<Findings> {
  const tables = parts.filter((part) => part !== 'All');
  const groups = tables.length === 0 ? [] : groupsOf(numbers, ROWS_AT_ONCE).map((some): Selection => ({ numbers: some, parts: tables, ways }));
  // Every `f32` takes so long that each row has a program of its own. They come first, since the others fill what time is left.
  const takesHalf = (number: number): boolean => /^\S+ (?:maybe_)?f32 /.test(table.names[number] ?? '');
  const sweeps = parts.includes('All') ? numbers.filter(takesHalf).map((number): Selection => ({ numbers: [number], parts: ['All'], ways })) : [];
  const all = await inParallel([...sweeps, ...groups], jobs, (selection) => judgeGroup(table, selection));
  const records = all.flatMap((findings) => findings.records);
  const missing = missingRecords(table.answers, { numbers, parts }, records);
  const [first] = missing;
  return {
    mismatches: all.flatMap((findings) => findings.mismatches),
    problems: [...all.flatMap((findings) => findings.problems), ...(first === undefined ? [] : [`${missing.length} records of the official compiler are missing here, the first of ${describePlace(table.names, first)}`])],
    counts: { cases: sum(all, (it) => it.counts.cases), defined: sum(all, (it) => it.counts.defined), nans: sum(all, (it) => it.counts.nans) },
    records,
    interpreted: sum(all, (it) => it.interpreted),
    answered: sum(all, (it) => it.answered),
  };
}
