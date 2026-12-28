/* Compiles programs that are files of MIR, many into one executable, runs them and compares what each does with what it should. */
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';
import { compileFlags, compileSomeModules, linkProgram } from '../../../chain/lib/clang.ts';
import { describeCost, type Limits, runMeasured, within } from '../../../chain/lib/measure.ts';
import { keptFile } from '../../../chain/lib/kept.ts';
import { appleTools } from '../../../pins/apple.ts';
import { readPins } from '../../../pins/pins.ts';
import type { Tools } from './tools.ts';

/** The ways to compile a program: as while it is edited, as for a release, and with a second compiler that only gives its opinion. */
export const WAYS = ['O1', 'O3', 'llvm-O3'] as const;
export type Way = (typeof WAYS)[number];

/** Programs in a folder. For each there is `NAME.mir`, and `NAME.expected` has what it prints and then its exit status in a line. If there
 * is `NAME.input`, the program reads that. */
export interface Programs {
  readonly folder: string;
  /** Words of letters and digits */
  readonly names: readonly string[];
}

/** How a program went wrong. */
export interface Problem {
  readonly name: string;
  /** Nothing if it has no code yet */
  readonly way: Way | undefined;
  readonly kind: 'refused' | 'uncompiled' | 'wrong';
  readonly what: string;
}

/** How to run them. */
export interface RunRequest {
  readonly tools: Pick<Tools, 'translate' | 'runtime'>;
  readonly ways: readonly Way[];
  /** A folder that each batch makes one of its own in, and removes. */
  readonly work: string;
  /** How many programs of clang and threads of the linker run at once */
  readonly jobs: number;
  /** The most seconds that a program may run, if that isn't `SECONDS` */
  readonly seconds?: number;
  /** Says what is wrong with the runs of a program, a line for each thing, in place of a comparison with `NAME.expected` */
  readonly examine?: (name: string, runs: readonly Run[], way: Way) => readonly string[];
}

/** What one run of a program did. */
export interface Run {
  readonly name: string;
  /** What its stack was filled with, as two digits */
  readonly stack: string;
  /** Its exit status as a shell gives it, or what it had too much of */
  readonly ended: string;
  readonly output: Buffer;
}

/** The most seconds that a program may run. All that end need less than one, unless the computer is busy. */
const SECONDS = 60;

/** What the translator may take. The largest batches need 0.2 GB, and a 40th of a second for each program. */
const TRANSLATE_LIMITS: Limits = { seconds: 600, bytes: 2 ** 30 };

/** What one clang or linker may take. The largest batches need a third of the memory. */
const COMPILER_LIMITS: Limits = { seconds: 3600, bytes: 3 * 2 ** 30 };

/** What `batch.c` fills the stack with before each of the two runs of a program. */
export const STACKS = ['00', 'a5'];

/** The size of what the generator's programs print at once: a number for the statement, and a value. */
const RECORD = 16;

/** How much of an error is kept. */
const SHOWN_LINES = 12;
const SHOWN_LENGTH = 2000;

const RUNNER = join(import.meta.dirname, '../batch.c');

/** Whether functions keep their frames when they end with a call, as `vrc` has it for this way. */
export function keepsFrames(way: Way): boolean {
  return way === 'O1';
}

/** Has the translator write the modules of all programs to a folder, for a way to compile them. Gives why it refuses some. */
export function translate({ tools, jobs }: RunRequest, { folder, names }: Programs, way: Way, modules: string): Problem[] {
  const files = new Map(names.map((name) => [join(folder, `${name}.mir`), name]));
  const [shell, ...limited] = within(TRANSLATE_LIMITS);
  const { status, signal, stderr, error } = spawnSync(shell, [...limited, tools.translate, 'programs', '--threads', String(jobs), ...(keepsFrames(way) ? ['--keep-frames'] : []), modules, ...files.keys()], { encoding: 'utf8', maxBuffer: Number.POSITIVE_INFINITY });
  if (error !== undefined) throw error;
  const refusals = new Map<string, string[]>();
  for (const line of stderr.split('\n')) {
    const [, file, why] = /^error: (.+?\.mir): (.*)$/.exec(line) ?? [];
    const name = files.get(file ?? '');
    if (name !== undefined && why !== undefined) refusals.set(name, [...(refusals.get(name) ?? []), why]);
  }
  // Only a refusal of single programs lets the others go on.
  if (status !== 0 && (status !== 1 || refusals.size === 0)) throw new Error(`translate ended with ${signal ?? status} (it may take ${describeCost(TRANSLATE_LIMITS)}): ${stderr.trim()}`);
  return [...refusals].map(([name, why]) => ({ name, way: undefined, kind: 'refused', what: why.join('. ') }));
}

/** The clang of a way, and flags with which it leaves nothing for the linker to compile. */
export function clangOf(way: Way): { readonly clang: string; readonly flags: readonly string[] } {
  if (way === 'llvm-O3') return { clang: join(homedir(), `.cache/vega/llvm-${readPins().tools.llvm}/bin/clang`), flags: ['-O3', '-ffp-contract=off', '-Wno-override-module'] };
  return { clang: appleTools().clang, flags: compileFlags(way).filter((flag) => !flag.startsWith('-flto')) };
}

/** Compiles modules, and gives the objects, which go to a new folder. */
async function compile({ jobs }: RunRequest, modules: readonly string[], way: Way, folder: string): Promise<readonly string[]> {
  const limits = COMPILER_LIMITS;
  if (way !== 'llvm-O3') return (await compileSomeModules(modules, way, folder, { jobs, limits })).objects;
  // The linker of Apple can't read what this clang would leave for it.
  return (await compileSomeModules(modules, 'O3', folder, { jobs, limits, other: clangOf(way) })).objects;
}

/** Reads what `batch.c` writes. */
export function readRuns(results: Buffer): Run[] {
  const runs: Run[] = [];
  for (let at = 0; at < results.length; ) {
    const end = results.indexOf('\n', at);
    const [name, stack, ended, size] = results.toString('latin1', at, end).split(' ');
    if (name === undefined || stack === undefined || ended === undefined || !/^\d+$/.test(size ?? '')) throw new Error('the results of a batch are cut off');
    at = end + 1 + Number(size);
    runs.push({ name, stack, ended, output: results.subarray(end + 1, at) });
  }
  return runs;
}

/** Writes the record with this number for a reader, or the exit status if that comes instead. */
function describeRecord(all: Buffer, index: number): string {
  const record = all.subarray(index * RECORD, (index + 1) * RECORD);
  if (record.length < RECORD) return `the end with ${JSON.stringify(record.toString('latin1').trim())}`;
  return `${record.readBigUInt64LE(0)}: 0x${record.readBigUInt64LE(8).toString(16)}`;
}

/** Says where a run first differs from what is expected, or nothing if it doesn't. */
export function differenceOf({ stack, ended, output }: Run, expected: Buffer): string | undefined {
  const all = Buffer.concat([output, Buffer.from(`${ended}\n`)]);
  if (all.equals(expected)) return undefined;
  const first = all.findIndex((byte, index) => byte !== expected[index]);
  const index = Math.floor((first === -1 ? all.length : first) / RECORD);
  return `with ${stack} in its stack, record ${index} is ${describeRecord(all, index)}, and not ${describeRecord(expected, index)}`;
}

/** Says what is wrong with the runs of a program, or nothing if both did what is expected. */
export function problemOf(runs: readonly Run[], expected: Buffer): string | undefined {
  for (const run of runs) {
    const difference = differenceOf(run, expected);
    if (difference !== undefined) return difference;
  }
  const missing = STACKS.find((stack) => !runs.some((run) => run.stack === stack));
  return missing && `there is no run with ${missing} in its stack`;
}

/** What to put into one executable. */
export interface Linking {
  readonly names: readonly string[];
  /** The objects of the programs, and those of the runtime */
  readonly objects: readonly string[];
  readonly level: 'O1' | 'O3';
  readonly jobs: number;
  /** A folder for all files that this makes */
  readonly work: string;
}

/** Links programs with the one that runs them, and gives its path. */
export async function buildBatch({ names, objects, level, jobs, work }: Linking): Promise<string> {
  const { clang, sdk } = appleTools();
  writeFileSync(join(work, 'programs.inc'), names.map((name) => `PROGRAM(${name})\n`).join(''));
  const options = ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-O2', '-Wall', '-Wextra', '-Werror', '-I', work];
  await runMeasured(clang, [...options, '-c', RUNNER, '-o', join(work, 'batch.o')]);
  const executable = join(work, 'batch');
  await linkProgram({ name: 'batch', inputs: [...objects, join(work, 'batch.o')], level, out: executable, jobs, limits: COMPILER_LIMITS });
  return executable;
}

/** Runs programs that are in one executable, or reads what the same one has done before with the same input. These only compute, so they
 * would do that again. `keep` is for whoever finds that all of it is right. */
export async function runExecutable(executable: string, { folder, names }: Programs, seconds: number, work: string): Promise<{ readonly runs: readonly Run[]; readonly keep: () => void }> {
  const results = join(work, 'results');
  const inputs = names.map((name) => join(folder, `${name}.input`)).filter((file) => existsSync(file));
  const kept = keptFile(['results of a batch', String(seconds), ...inputs.map((file) => basename(file))], [executable, ...inputs]);
  const isKnown = kept?.take(results) ?? false;
  if (!isKnown) await runMeasured(executable, [results, String(seconds), folder]);
  const runs = readRuns(readFileSync(results));
  // One that had too much of something, which is a word here, may have waited for a busy computer.
  const isWhole = runs.every(({ ended }) => /^\d+$/.test(ended));
  return { runs, keep: () => { if (!isKnown && isWhole) kept?.keep(results); } };
}

/** Puts programs that are compiled already into one executable, runs them and compares each with what is expected. The executable
 * goes to the folder `work`. */
export async function runTogether({ tools, jobs, seconds = SECONDS, examine }: RunRequest, { folder, names }: Programs, way: Way, objects: readonly string[], work: string): Promise<Problem[]> {
  const level = way === 'O3' ? 'O3' : 'O1';
  const executable = await buildBatch({ names, objects: [...objects, ...tools.runtime], level, jobs, work });
  const { runs: own, keep } = await runExecutable(executable, { folder, names }, seconds, work);
  const all = Map.groupBy(own, ({ name }) => name);
  const problems = names.flatMap((name) => {
    const runs = all.get(name) ?? [];
    const whats = examine === undefined ? [problemOf(runs, readFileSync(join(folder, `${name}.expected`))) ?? []].flat() : examine(name, runs, way);
    return whats.map((what): Problem => ({ name, way, kind: 'wrong', what }));
  });
  if (problems.length === 0) keep();
  return problems;
}

/** Gives the first lines of an error. A compiler that crashes writes many. */
function describeError(error: unknown): string {
  return String(error).split('\n').slice(0, SHOWN_LINES).join('\n').slice(0, SHOWN_LENGTH);
}

/** Does something with programs. If that fails, it does it with each half of them, until it is known which are the ones that make it fail. */
async function narrowDown(programs: Programs, way: Way | undefined, action: (some: Programs) => Promise<Problem[]>): Promise<Problem[]> {
  const { folder, names } = programs;
  try {
    return await action(programs);
  } catch (error) {
    const [name, another] = names;
    if (name === undefined) throw error;
    if (another === undefined) return [{ name, way, kind: 'uncompiled', what: describeError(error) }];
    const middle = Math.ceil(names.length / 2);
    const halves = [names.slice(0, middle), names.slice(middle)];
    const problems: Problem[] = [];
    for (const half of halves) problems.push(...(await narrowDown({ folder, names: half }, way, action)));
    return problems;
  }
}

/** Does something in a new folder, and removes that. */
export async function inFolder<Result>(parent: string, action: (folder: string) => Promise<Result>): Promise<Result> {
  const folder = mkdtempSync(join(parent, 'batch-'));
  try {
    return await action(folder);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Translates programs, compiles them in each way, and runs them. Gives what is wrong. */
export function judgePrograms(request: RunRequest, programs: Programs): Promise<Problem[]> {
  const judge = (some: Programs): Promise<Problem[]> => inFolder(request.work, async (folder) => {
    const problems: Problem[] = [];
    let { names } = some;
    for (const ways of Map.groupBy(request.ways, keepsFrames).values()) {
      const [first = 'O1'] = ways;
      const modules = join(folder, `modules-${first}`);
      const refusals = names.length === 0 ? [] : translate(request, { ...some, names }, first, modules);
      problems.push(...refusals);
      names = names.filter((name) => !refusals.some((refusal) => refusal.name === name));
      if (names.length === 0) continue;
      for (const way of ways) problems.push(...(await judgeWay(request, { ...some, names }, modules, way)));
    }
    return problems;
  });
  return narrowDown(programs, undefined, judge);
}

/** Compiles programs in one way, whose modules are in a folder with those of others, and runs them. */
function judgeWay(request: RunRequest, programs: Programs, modules: string, way: Way): Promise<Problem[]> {
  return narrowDown(programs, way, (some) => inFolder(request.work, async (folder) => {
    const names = new Set(some.names);
    const own = readdirSync(modules).filter((file) => names.has(file.slice(0, file.indexOf('.')))).toSorted();
    const objects = await compile(request, own.map((file) => join(modules, file)), way, join(folder, 'objects'));
    return runTogether(request, some, way, objects, folder);
  }));
}
