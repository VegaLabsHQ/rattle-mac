/* Compiles the programs of the official tests in each way, runs them, and compares what each does with what its test says. */
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileRuntime } from '../../../chain/lib/clang.ts';
import { inParallel } from '../../../chain/lib/measure.ts';
import { sha256 } from '../../../chain/lib/sha256.ts';
import { ensureTranslator } from '../../../chain/lib/translator.ts';
import { type Counts, failure, type Outcome } from '../../lib/result.ts';
import { judgePrograms, type Problem, type Run, type RunRequest, STACKS, type Way } from '../../mir/lib/programs.ts';
import type { Expected } from './tests.ts';
import { MAGIC_BYTES, MAGICS } from './written.ts';

/** An executable of an official test. */
export interface Executable {
  readonly id: string;
  readonly expected: Expected;
  /** The file with its MIR */
  readonly mir: string;
  /** The ways in which it is judged */
  readonly ways: readonly Way[];
}

/** Executables that are one program and have to do the same, as those of a test do that builds a program in several ways. */
export interface Group {
  readonly ids: readonly string[];
  readonly expected: Expected;
  readonly mir: string;
  readonly ways: readonly Way[];
  /** The size of the MIR */
  readonly bytes: number;
}

/** What is wrong with an executable. */
export interface Wrong {
  readonly id: string;
  readonly way: Way | undefined;
  readonly what: string;
}

/** A program that was compiled in a way and run. */
export interface Judged {
  readonly group: Group;
  readonly way: Way;
}

/** What became of some programs. */
export interface Judgement {
  readonly judged: readonly Judged[];
  readonly wrong: readonly Wrong[];
}

/** What to judge with. */
export interface JudgeRequest {
  /** How many programs of clang and threads of the linker run at once */
  readonly jobs: number;
  /** A folder for all files that this makes */
  readonly work: string;
  /** Another translator than that of this worktree */
  readonly translate?: string;
}

/** How much MIR goes into one executable, and how many programs. clang needs half a gigabyte for the largest single program. */
const BATCH_BYTES = 6 << 20;
const BATCH_PROGRAMS = 100;

/** How many batches are judged side by side. */
const AT_ONCE = 3;

/** How many lines of an output are shown, and how much of each. */
const SHOWN_LINES = 3;
const SHOWN_LENGTH = 120;

/** Puts executables together that would do the same in every way. */
export function groupPrograms(executables: readonly Executable[]): Group[] {
  const keyOf = ({ mir, ways, expected: { output, status, input } }: Executable): string => sha256(JSON.stringify([mir, ways, status, sha256(output), input && sha256(input)]));
  return [...Map.groupBy(executables, keyOf).values()].flatMap((same) => {
    const [first] = same;
    return first === undefined ? [] : [{ ids: same.map(({ id }) => id), expected: first.expected, mir: first.mir, ways: first.ways, bytes: statSync(first.mir).size }];
  });
}

/** Splits groups into batches, each with at most so many bytes and programs unless a single program has more. */
export function batchesOf(groups: readonly Group[]): Group[][] {
  const batches: Group[][] = [];
  let left = 0;
  // The largest come first, so that none of them is left for the end.
  for (const group of groups.toSorted((a, b) => b.bytes - a.bytes)) {
    const last = batches.at(-1);
    if (last === undefined || group.bytes > left || last.length === BATCH_PROGRAMS) {
      batches.push([group]);
      left = BATCH_BYTES;
    } else last.push(group);
    left -= group.bytes;
  }
  return batches;
}

/** Shows some lines of an output. */
function show(lines: readonly string[]): string {
  const shown = lines.slice(0, SHOWN_LINES).map((line) => JSON.stringify(line.slice(0, SHOWN_LENGTH)));
  return [...shown, ...(lines.length > SHOWN_LINES ? [`and ${lines.length - SHOWN_LINES} more lines`] : [])].join(', ');
}

/** Says how what a program printed differs from what it should have, or nothing if it doesn't. */
function outputDifference(output: Buffer, expected: Buffer): string | undefined {
  if (output.equals(expected)) return undefined;
  const [own, wanted] = [output, expected].map((bytes) => bytes.toString('latin1').split('\n'));
  const first = own?.findIndex((line, index) => line !== wanted?.[index]) ?? 0;
  const from = first === -1 ? (own?.length ?? 0) : first;
  return `from line ${from + 1} on it printed ${show(own?.slice(from) ?? []) || 'nothing'}, and not ${show(wanted?.slice(from) ?? []) || 'nothing'}`;
}

/** Says what is wrong with the runs of a program, a line for each. */
export function whatIsWrong({ output, status }: Expected, runs: readonly Run[]): string[] {
  return STACKS.flatMap((stack) => {
    const run = runs.find((one) => one.stack === stack);
    if (run === undefined) return [`there is no run with ${stack} in its stack`];
    const ends = run.ended === String(status) ? undefined : `it ended with ${run.ended}, and not ${status}`;
    return [outputDifference(run.output, output), ends].flatMap((what) => (what === undefined ? [] : [`with ${stack} in its stack, ${what}`]));
  });
}

/** Finds the programs of which nothing says how they did in one of their ways: they neither ran nor failed to be built. */
export function findUnjudged(groups: readonly Group[], { judged, wrong }: Judgement): Wrong[] {
  return groups.flatMap((group) => {
    const failed = wrong.filter(({ id }) => id === group.ids[0]);
    const isKnown = (way: Way): boolean => judged.some((one) => one.group === group && one.way === way) || failed.some((one) => one.way === way || one.way === undefined);
    return group.ways.filter((way) => !isKnown(way)).flatMap((way) => group.ids.map((id) => ({ id, way, what: 'not judged: it never ran' })));
  });
}

/** Prints what is wrong, and gives the result. */
export function outcomeOf(wrong: readonly Wrong[], counts: Counts): Outcome {
  const lines = wrong.map(({ id, way, what }) => `${id}${way === undefined ? '' : ` as ${way}`} is ${what.replaceAll('\n', ' | ')}`);
  for (const line of lines) console.log(`problem: ${line}`);
  const [first] = lines;
  return first === undefined ? { result: 'pass', counts } : { ...failure(`${new Set(wrong.map(({ id }) => id)).size} programs are wrong, the first: ${first}`), counts };
}

/** Judges some groups together. The names of their programs are numbers, since those of the tests can't be parts of symbols. */
async function judgeBatch(request: Omit<RunRequest, 'examine'>, groups: readonly Group[]): Promise<Judgement> {
  const folder = mkdtempSync(join(request.work, 'programs-'));
  try {
    const named = new Map(groups.map((group, index) => [`p${index}`, group]));
    for (const [name, { mir, expected }] of named) {
      symlinkSync(mir, join(folder, `${name}.mir`));
      if (expected.input !== undefined) writeFileSync(join(folder, `${name}.input`), expected.input);
    }
    const judged: Judged[] = [];
    const examine = (name: string, runs: readonly Run[], way: Way): readonly string[] => {
      const group = named.get(name);
      if (group === undefined) return [`${name} is no program of this batch`];
      judged.push({ group, way });
      return whatIsWrong(group.expected, runs);
    };
    const problems = await judgePrograms({ ...request, examine }, { folder, names: [...named.keys()] });
    const wrong = problems.flatMap(({ name, way, kind, what }: Problem) => (named.get(name)?.ids ?? [name]).map((id) => ({ id, way, what: `${kind}: ${what}` })));
    return { judged, wrong };
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Judges programs, each in its ways, and gives what is wrong with them. */
export async function judgeGroups(groups: readonly Group[], { jobs, work, translate = ensureTranslator() }: JudgeRequest): Promise<Judgement> {
  const own = mkdtempSync(join(work, 'judge-'));
  try {
    const { objects } = await compileRuntime(join(own, 'runtime'));
    const runtime = objects.filter((file) => !file.endsWith('/start.o'));
    const batchWork = join(own, 'batches');
    mkdirSync(batchWork);
    const request = { tools: { translate, runtime }, work: batchWork, jobs: Math.max(1, Math.ceil(jobs / AT_ONCE)) };
    const batches = [...Map.groupBy(groups, ({ ways }) => ways.join()).values()].flatMap(batchesOf);
    const judgements = await inParallel(batches, Math.min(AT_ONCE, jobs), (batch) => judgeBatch({ ...request, ways: batch[0]?.ways ?? [] }, batch));
    const all = { judged: judgements.flatMap(({ judged }) => judged), wrong: judgements.flatMap(({ wrong }) => wrong) };
    return { ...all, wrong: [...all.wrong, ...findUnjudged(groups, all)] };
  } finally {
    rmSync(own, { recursive: true, force: true });
  }
}

/** How many functions a program's MIR has. */
export function countFunctions(mir: string): number {
  const bytes = readFileSync(mir);
  const countAt = MAGICS.get(bytes.toString('latin1', 0, MAGIC_BYTES));
  if (countAt === undefined) throw new Error(`${mir} is no program`);
  return bytes.readUInt32LE(countAt);
}
