/* Measures how long it takes from an edit of one line to a linked program, in the program of 200,000 lines that `gen.ts` makes.
 * usage: node judge/sample/measure.ts [--rounds COUNT]
 * It prints tables with the medians, by the parts of a build, and ends with a result for `judge/run.ts`. Any other work on this
 * computer makes the times longer. */
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { type Cost, describeCost, runMeasured } from '../../chain/lib/measure.ts';
import { runText } from '../../chain/lib/run.ts';
import { developmentVrc } from '../../chain/toolchain.ts';
import { readObject } from '../lib/json.ts';
import { REPOSITORY, runSteps } from '../lib/steps.ts';
import { CENTER, type Edit, EDITS, PROGRAM, SEED, writeSample } from './gen.ts';

/** What `vrc build` tells about the parts of a build, in the order in which they come. */
const PARTS = ['start', 'frontEnd', 'translation', 'modules', 'linking'] as const;
const COUNTS = ['stepsRun', 'steps', 'modulesCompiled', 'modulesInAll'] as const;
type Timings = Readonly<Record<(typeof PARTS)[number] | (typeof COUNTS)[number], number>>;

/** One build after an edit, in seconds. */
interface Round {
  /** From the start of `vrc` to its end */
  readonly total: number;
  readonly timings: Timings;
  /** The first run of the new program, which macOS checks before it starts, and the second one */
  readonly runs: readonly [first: number, second: number];
}

/** The most that each kind of edit may take in all, in seconds. `vrc/README.md` has these limits too. */
const MOST_SECONDS = [3, 3, 8];
/** The most that clang and the linker may take of that, for the first two. */
const MOST_BACK_END = 1;
/** The most for a build with an empty store. */
const MOST_FIRST = { dev: 60, release: 180 };
const MOST_BYTES = 12e9;

const WORK = join(REPOSITORY, 'build/sample');
const FOLDER = join(WORK, 'program');
const MANIFEST = join(FOLDER, 'vrc.json');
const TIMINGS = join(WORK, 'timings.json');
const OUT = join(WORK, 'out', PROGRAM);
const LOOK_AGAIN = 50;

const vrcWords = (command: string, ...more: readonly string[]): string[] => [command, '--manifest', MANIFEST, '--store', join(WORK, 'store'), ...more];
const buildWords = (...more: readonly string[]): string[] => vrcWords('build', '--out', OUT, '--timings', TIMINGS, ...more);

function median(values: readonly number[]): number {
  const sorted = values.toSorted((a, b) => a - b);
  const [low, high] = [sorted[Math.floor((sorted.length - 1) / 2)], sorted[Math.ceil((sorted.length - 1) / 2)]];
  if (low === undefined || high === undefined) throw new Error('there is no median of nothing');
  return (low + high) / 2;
}

function secondsOf(action: () => void): number {
  const start = performance.now();
  action();
  return (performance.now() - start) / 1000;
}

function readTimings(): Timings {
  const raw = readObject(TIMINGS);
  const number = (name: string): number => {
    const value = raw[name];
    if (typeof value !== 'number') throw new Error(`vrc gave no number for ${name}`);
    return value;
  };
  return {
    start: number('start'),
    frontEnd: number('frontEnd'),
    translation: number('translation'),
    modules: number('modules'),
    linking: number('linking'),
    stepsRun: number('stepsRun'),
    steps: number('steps'),
    modulesCompiled: number('modulesCompiled'),
    modulesInAll: number('modulesInAll'),
  };
}

/** The memory that a process and all below it have now. What they share counts for each of them. */
function bytesBelow(top: number): number {
  const processes = runText('/bin/ps', ['-Ao', 'pid=,ppid=,rss=']).split('\n').map((line) => line.trim().split(/\s+/).map(Number));
  const family = new Set([top]);
  let bytes = 0;
  // A process has a larger number than the one that started it, unless the numbers have started over.
  for (const [pid = 0, parent = 0, kilobytes = 0] of processes.toSorted(([a = 0], [b = 0]) => a - b)) {
    if (!family.has(pid) && !family.has(parent)) continue;
    family.add(pid);
    bytes += kilobytes * 1024;
  }
  return bytes;
}

/** Runs a build, and looks at the memory of all its processes together again and again. */
async function runWatched(vrc: string, words: readonly string[]): Promise<Cost> {
  const start = performance.now();
  const child = spawn(vrc, words, { stdio: ['ignore', 'ignore', 'inherit'] });
  const ended = once(child, 'close');
  let bytes = 0;
  const timer = setInterval(() => {
    if (child.pid !== undefined) bytes = Math.max(bytes, bytesBelow(child.pid));
  }, LOOK_AGAIN);
  const [status]: unknown[] = await ended.finally(() => clearInterval(timer));
  if (status !== 0) throw new Error(`${vrc} ${words.join(' ')} failed`);
  return { seconds: (performance.now() - start) / 1000, bytes };
}

/** Runs the program that was built. Gives what it printed. */
function runProgram(): string {
  const { stdout, status, error } = spawnSync(OUT, { encoding: 'utf8' });
  if (error !== undefined) throw error;
  if (status !== 0) throw new Error(`${OUT} ended with ${status}`);
  return stdout;
}

/** Changes the number in the line of an edit. */
function edit({ file, before }: Edit, value: number): void {
  const path = join(FOLDER, file);
  const [head, tail, ...others] = readFileSync(path, 'utf8').split(before);
  if (head === undefined || tail === undefined || others.length > 0) throw new Error(`${file} doesn't have \`${before}\` once`);
  writeFileSync(path, `${head}${before}${tail.replace(/^\d+/, String(value))}`);
}

/** Makes an edit, and builds and runs the program. */
function oneRound(vrc: string, what: Edit, value: number, before: string): { readonly round: Round; readonly output: string } {
  edit(what, value);
  const total = secondsOf(() => {
    const { status, stderr } = spawnSync(vrc, buildWords(), { encoding: 'utf8' });
    if (status !== 0) throw new Error(stderr);
  });
  let output = '';
  const first = secondsOf(() => (output = runProgram()));
  if (output === before) throw new Error(`the program prints the same after an edit of ${what.what}`);
  return { round: { total, timings: readTimings(), runs: [first, secondsOf(runProgram)] }, output };
}

function row(cells: readonly (string | number)[]): string {
  return `| ${cells.map((cell) => (typeof cell === 'number' ? cell.toFixed(2) : cell)).join(' | ')} |`;
}

/** The medians of an edit's rounds as a row of a table, and what is over its limit. */
function sumUp({ what }: Edit, rounds: readonly Round[], most: number, mostBackEnd: number | undefined): { readonly line: string; readonly problems: readonly string[] } {
  const total = median(rounds.map((round) => round.total));
  const backEnd = median(rounds.map(({ timings }) => timings.modules + timings.linking));
  const parts = PARTS.map((part) => median(rounds.map(({ timings }) => timings[part])));
  const compiled = median(rounds.map(({ timings }) => timings.modulesCompiled));
  const largest = Math.max(...rounds.map((round) => round.total));
  const [first, second] = [median(rounds.map(({ runs }) => runs[0])), median(rounds.map(({ runs }) => runs[1]))];
  return {
    line: row([what, total, largest, ...parts, String(compiled), first, second]),
    problems: [
      ...(total > most ? [`an edit of ${what} takes ${total.toFixed(2)} s, and not ${most}`] : []),
      ...(mostBackEnd !== undefined && backEnd > mostBackEnd ? [`after an edit of ${what}, clang and the linker take ${backEnd.toFixed(2)} s, and not ${mostBackEnd}`] : []),
    ],
  };
}

/** Builds the program with an empty store, for each level. */
async function measureFirst(vrc: string): Promise<void> {
  const problems: string[] = [];
  const lines: string[] = [];
  // The store has the MIR from the first of them on. So the second also has an empty one.
  for (const [level, options] of [['release', ['--release']], ['dev', []]] as const) {
    rmSync(join(WORK, 'store'), { recursive: true, force: true });
    const { seconds, bytes } = await runWatched(vrc, buildWords(...options));
    const timings = readTimings();
    lines.push(row([level, seconds, ...PARTS.map((part) => timings[part]), String(timings.modulesInAll), `${(bytes / 1e9).toFixed(1)} GB`]));
    if (seconds > MOST_FIRST[level]) problems.push(`the first ${level} build takes ${seconds.toFixed(1)} s, and not ${MOST_FIRST[level]}`);
    if (bytes > MOST_BYTES) problems.push(`the first ${level} build has ${(bytes / 1e9).toFixed(1)} GB of memory, and not ${MOST_BYTES / 1e9}`);
  }
  console.log(['\nfirst builds, in seconds:', row(['level', 'total', ...PARTS, 'modules in all', 'memory of all processes']), ...lines].join('\n'));
  if (problems.length > 0) throw new Error(problems.join('. '));
}

/** Makes each edit some times. */
function measureEdits(vrc: string, rounds: number): void {
  const problems: string[] = [];
  const lines: string[] = [];
  let output = runProgram();
  for (const [index, what] of EDITS.entries()) {
    const all: Round[] = [];
    for (let number = 1; number <= rounds; number++) {
      const { round, output: next } = oneRound(vrc, what, 1000 + number, output);
      output = next;
      all.push(round);
    }
    const { line, problems: own } = sumUp(what, all, MOST_SECONDS[index] ?? 0, index < 2 ? MOST_BACK_END : undefined);
    lines.push(line);
    problems.push(...own);
  }
  const head = row(['medians, in seconds', 'total', 'longest', ...PARTS, 'modules compiled', 'first run', 'second run']);
  console.log([`\n${rounds} edits of one line of each:`, head, ...lines].join('\n'));
  if (problems.length > 0) throw new Error(problems.join('. '));
}

/** Tells how much memory the largest processes have that work on the large crate. */
async function measureMemory(vrc: string): Promise<void> {
  const own = EDITS.find(({ file }) => file.startsWith(`${CENTER}/`));
  if (own === undefined) throw new Error(`no edit is in ${CENTER}`);
  // The largest process of a check is the compiler. `vrc` itself only grows when it translates.
  edit(own, 1);
  const check = await runMeasured(vrc, vrcWords('check'), { isQuiet: true });
  const build = await runMeasured(vrc, buildWords(), { isQuiet: true });
  console.log(`\nafter an edit of ${CENTER}:\nthe compiler: ${describeCost(check)}\nvrc: ${describeCost(build)}`);
}

const { rounds: asked = '20' } = parseArgs({ options: { rounds: { type: 'string' } } }).values;
if (!/^[1-9]\d*$/.test(asked)) throw new Error('usage: node judge/sample/measure.ts [--rounds COUNT]');
const rounds = Number(asked);
rmSync(WORK, { recursive: true, force: true });
mkdirSync(WORK, { recursive: true });
const files = writeSample(FOLDER, SEED);
const vrc = developmentVrc();
// macOS checks a program when it first starts, and these two are not what is measured.
await runMeasured(vrc, ['check', '--manifest', join(REPOSITORY, 'judge/sample/hello/vrc.json'), '--store', join(WORK, 'other-store')], { isQuiet: true });
await runSteps([
  { name: 'first builds', check: async () => (await measureFirst(vrc), { files: files.length }) },
  { name: 'edits', check: () => (measureEdits(vrc, rounds), { rounds: rounds * EDITS.length }) },
  { name: 'memory', check: async () => (await measureMemory(vrc), { builds: 2 }) },
]);
