/* Checks how Rattle calls C and how C calls Rattle, against what the pinned clang makes of the same declarations.
 * usage: node judge/csig/run.ts [--count COUNT] [--seed SEED]   checks all of the following
 *        node judge/csig/run.ts --direction out [--count COUNT] [--seed SEED]
 *          calls C functions with random signatures, and prints how often each type was at each position
 *        node judge/csig/run.ts --direction in [--count COUNT] [--seed SEED]
 *          has C call Rattle functions with random signatures, and checks that these keep the registers that a function has to
 *        node judge/csig/run.ts --objc
 *          sends messages like those of an app with a window, Metal and sound, one for each signature
 * It needs the toolchain of this worktree. The last line of the output is the result, which `judge/run.ts` reads. */
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { officialFolder } from '../../chain/fetch.ts';
import { inParallel } from '../../chain/lib/measure.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../lib/steps.ts';
import { callbackControl, control } from './control.ts';
import { type Direction, generate, SIGNATURES } from './generate.ts';
import { messages } from './objc.ts';
import { MOST_PARAMETERS } from './prelude.ts';
import { type ForeignProgram, runForeign } from './program.ts';
import { checkVariadics } from './variadic.ts';

const WORK = join(REPOSITORY, 'build/csig');

/** How many programs are built at once. Each is mostly one clang, of less than 0.5 GB. */
const JOBS = Math.min(8, availableParallelism());

/** The options for the C code of a random program. Its values are of one place in memory, which has another type for each call. */
const C_OPTIONS = ['-std=c23', '-fno-strict-aliasing', '-w'];

/** The official programs that call C and end with the status 0 if all is right. */
const OFFICIAL = ['values', 'libc', 'transparent'];

/** Makes a folder for one part, without what an earlier run left there. */
function emptyFolder(name: string): string {
  const folder = join(WORK, name);
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  return folder;
}

/** Writes the source of a program into a folder of its own in this one, builds it there and runs it. */
async function runGenerated(folder: string, source: { readonly rattle: string; readonly c: string }, program: Pick<ForeignProgram, 'name' | 'libraries' | 'variadics' | 'isQuiet'>): Promise<void> {
  const own = join(folder, program.name);
  const [root, c] = ['main.rt', join(own, 'main.c')];
  mkdirSync(own);
  writeFileSync(join(own, root), source.rattle);
  writeFileSync(c, source.c);
  await runForeign({ ...program, folder: own, root, c: [c], cOptions: C_OPTIONS }, join(own, 'build'));
  // What a failed one was made of stays there.
  rmSync(own, { recursive: true });
}

/** Adds up tables with the same rows. */
function sumTables(tables: ReadonlyArray<ReadonlyMap<string, readonly number[]>>): Map<string, number[]> {
  const sum = new Map<string, number[]>();
  for (const [kind, row] of tables.flatMap((table) => [...table])) {
    const own = sum.get(kind) ?? row.map(() => 0);
    sum.set(kind, own.map((count, index) => count + (row[index] ?? 0)));
  }
  return sum;
}

function printTable(table: ReadonlyMap<string, readonly number[]>): void {
  const width = Math.max(...[...table.keys()].map((kind) => kind.length));
  const line = (name: string, cells: ReadonlyArray<number | string>): string => [name.padEnd(width), ...cells.map((cell) => String(cell).padStart(6))].join(' ');
  console.log(line('how often as the parameter', [...Array.from({ length: MOST_PARAMETERS }, (_, index) => index + 1), 'result']));
  for (const [kind, row] of table) console.log(line(kind, row));
}

/** Has one language call functions of the other with this many random signatures. */
async function callAll(direction: Direction, count: number, seed: number): Promise<Counts> {
  const folder = emptyFolder(direction);
  const sizes = Array.from({ length: Math.ceil(count / SIGNATURES) }, (_, number) => Math.min(SIGNATURES, count - number * SIGNATURES));
  const start = performance.now();
  const tables = await inParallel([...sizes.entries()], JOBS, async ([number, size]) => {
    const { name, table, variadics, ...source } = generate(direction, seed, number, size);
    await runGenerated(folder, source, { name, variadics });
    return table;
  });
  const table = sumTables(tables);
  printTable(table);
  console.log(`${count} signatures in ${((performance.now() - start) / 1000).toFixed(0)} s`);
  // A slice can't be a result. Such a place has no count at all.
  const least = Math.min(...[...table.values()].flat().filter((it) => it > 0));
  return { signatures: count, 'least of a type at a position': least };
}

/** Sends the messages of `objc.ts`. */
async function sendMessages(seed: number): Promise<Counts> {
  const { count: signatures, ...source } = messages(seed);
  await runGenerated(emptyFolder('objc'), source, { name: 'objc', libraries: ['objc'] });
  return { signatures };
}

/** Calls functions that are declared in another way, and some that don't keep a register, and checks that each is noticed. */
async function noticeWrongCalls(): Promise<Counts> {
  const folder = emptyFolder('control');
  const programs = [{ name: 'control', ...control() }, { name: 'callback_control', ...callbackControl() }];
  await inParallel(programs, JOBS, ({ name, rattle, c }) => runGenerated(folder, { rattle, c }, { name, isQuiet: true }));
  return { noticed: programs.reduce((sum, { count }) => sum + count, 0) };
}

/** Runs the official programs. */
async function runOfficial(): Promise<Counts> {
  const folder = join(officialFolder(), 'rattle/tests/ffi');
  await inParallel(OFFICIAL, JOBS, (name) => {
    const c = name === 'libc' ? [] : [join(folder, name, `${name}.c`)];
    return runForeign({ name, folder: join(folder, name), root: 'src/main.rt', c }, join(WORK, 'official', name));
  });
  return { programs: OFFICIAL.length };
}

function readNumber(text: string, least: number): number {
  if (!/^\d+$/.test(text) || Number(text) < least) throw new Error(`a whole number from ${least} on is needed, and not ${text}`);
  return Number(text);
}

const text = { type: 'string' } as const;
const { values } = parseArgs({ options: { direction: text, count: { ...text, default: '2000' }, seed: { ...text, default: '1' }, objc: { type: 'boolean', default: false } } });
const { direction, objc } = values;
if (direction !== undefined && ((direction !== 'out' && direction !== 'in') || objc)) throw new Error('usage: node judge/csig/run.ts [--direction out|in | --objc] [--count COUNT] [--seed SEED]');
const [count, seed] = [readNumber(values.count, 1), readNumber(values.seed, 0)];
const steps: readonly Step[] = [
  { name: 'control', check: noticeWrongCalls },
  { name: 'out', check: () => callAll('out', count, seed) },
  { name: 'in', check: () => callAll('in', count, seed) },
  { name: 'objc', check: () => sendMessages(seed) },
  { name: 'official', check: runOfficial },
  { name: 'variadic', check: checkVariadics },
];
const only = objc ? 'objc' : direction;
await runSteps(steps.filter(({ name }) => only === undefined || name === only));
