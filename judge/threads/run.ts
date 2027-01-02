/* Judges threads: the order of memory, stacks that overflow, very many starts, a long run, and work that is split among threads.
 * usage: node judge/threads/run.ts litmus [--minutes COUNT] [--per-shape]
 *                                                               programs whose outcome depends on the order of memory
 *        node judge/threads/run.ts atomics                      the instructions of atomic operations
 *        node judge/threads/run.ts stack [--real]               stacks that overflow, with frames of 40 sizes
 *        node judge/threads/run.ts churn [--starts COUNT]       threads that start and end
 *        node judge/threads/run.ts soak [--seconds COUNT]       all that threads share, for a time
 *        node judge/threads/run.ts split [--runs COUNT]         the same bits for any number of threads, and with --runs the time too
 *        node judge/threads/run.ts model                        asks the official interpreter again what `allowed.json` has
 * Several parts may be named. It needs the toolchain of this worktree. The last line of the output is the result, which
 * `judge/run.ts` reads. `README.md` says what each part shows. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { text } from 'node:stream/consumers';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { readPins } from '../../pins/pins.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../lib/steps.ts';
import { checkOperations, checkUpdates, disassemble } from './atomics.ts';
import { problemsOf, programNames, runControls, runReal, sumUp, tableOf, writeCounts } from './lib/litmus.ts';
import { readAllowed, writeAllowed } from './lib/model.ts';
import { REORDERED } from './lib/outcomes.ts';
import { build, capture, checkWeakIsRefused, FOLDER, weakVrc, WORK } from './lib/programs.ts';
import { medianRatios, readTimes, sameBits } from './lib/split.ts';
import { describeChange, readUsage, steadyProblem } from './lib/usage.ts';

const HARNESS = ['strong.c'];

const { values: options, positionals: parts } = parseArgs({
  allowPositionals: true,
  options: {
    minutes: { type: 'string', default: '30' },
    starts: { type: 'string', default: '10000000' },
    seconds: { type: 'string', default: '60' },
    runs: { type: 'string' },
    real: { type: 'boolean', default: false },
    'per-shape': { type: 'boolean', default: false },
  },
});

/** Reads a count that an option has. */
function countOf(name: string, value: string): number {
  if (!/^[1-9]\d*$/.test(value)) throw new Error(`--${name} takes a count, and not ${value}`);
  return Number(value);
}

async function buildLitmus(): Promise<{ readonly real: string; readonly swapped: string; readonly weak: string }> {
  return {
    real: await build({ name: 'litmus', parts: HARNESS }),
    swapped: await build({ name: 'litmus', features: ['swapped'], parts: HARNESS }),
    weak: await build({ name: 'litmus', parts: HARNESS, isWeak: true }),
  };
}

/** Runs the controls, and then the real programs for as long. Each program needs a control that went wrong, and enough runs for how seldom
 * that did. With `--per-shape`, one such program for each shape and order is enough, for which a minute is. */
async function checkLitmus(): Promise<Counts> {
  const minutes = countOf('minutes', options.minutes);
  const allowed = readAllowed();
  const { real, ...others } = await buildLitmus();
  const names = await programNames(real, allowed);
  const controls = await runControls(others, names, allowed, minutes);
  const { outcomes, tallies } = await runReal(real, names, allowed, controls, minutes);
  const rows = sumUp(names, allowed, controls, tallies);
  console.log(`\n${tableOf(rows)}\n\nall counts are in ${writeCounts(controls, outcomes)}\n`);
  const problems = problemsOf(names, allowed, controls, tallies, !options['per-shape']);
  if (problems.length > 0) throw new Error(problems.join('. '));
  const runs = [...tallies.values()].reduce((sum, tally) => sum + tally.runs, 0);
  return { programs: names.length, 'million runs': Math.round(runs / 1e6), 'weak controls': rows.reduce((sum, row) => sum + row.weak, 0), 'swapped controls': rows.reduce((sum, row) => sum + row.swapped, 0) };
}

/** Plain data that only accesses to other words order. The kernel orders the pipe too, so this shows only that such a program works. */
async function checkPipe(): Promise<Counts> {
  const rounds = '100000';
  const [slots, stale] = (await capture(await build({ name: 'pipe' }), [rounds])).trim().split(' ').map(Number);
  const [, seen] = (await capture(await build({ name: 'pipe', features: ['swapped'] }), [rounds])).trim().split(' ').map(Number);
  if (!(slots !== undefined && slots > 0) || stale !== 0) throw new Error(`${stale} of ${slots} slots were stale`);
  if (seen === undefined || seen !== slots) throw new Error(`the control, which tells of its data before it writes them, found ${seen} of ${slots} slots stale, and not all`);
  return { slots, 'stale in the control': seen };
}

/** Looks at the operations one by one, and at every update of the other programs. The same has to find the program without order, and no
 * release may have the `vrc` that makes such programs. */
async function checkAtomics(): Promise<Counts> {
  checkWeakIsRefused(weakVrc());
  const counts = { operations: 0, updates: 0, 'found in the control': 0 };
  const soak = { name: 'soak', parts: ['usage.c'] };
  for (const level of ['O1', 'O3'] as const) {
    const real = await disassemble(await build({ name: 'atomics', level }));
    const operations = checkOperations(real);
    const all = [operations, checkUpdates(real), checkUpdates(await disassemble(await build({ ...soak, level })))];
    const problems = all.flatMap((it) => it.problems);
    if (problems.length > 0) throw new Error(`${level}: ${problems.slice(0, 10).join('. ')}`);
    if (all.some((it) => it.checked === 0)) throw new Error(`${level}: no update was found, so none was checked`);
    counts.operations += operations.checked;
    counts.updates += all.slice(1).reduce((sum, it) => sum + it.checked, 0);
    const weak = checkOperations(await disassemble(await build({ name: 'atomics', level, isWeak: true })));
    if (weak.problems.length !== weak.checked) throw new Error(`${level}: only ${weak.problems.length} of ${weak.checked} operations were found to be without order in a program where all are`);
    if (checkUpdates(await disassemble(await build({ ...soak, level, isWeak: true }))).problems.length === 0) throw new Error(`${level}: the updates of the library seem to have an order in a program where none has`);
    counts['found in the control'] += weak.problems.length;
  }
  return counts;
}

/** How a program that overflows its stack ended. */
interface Overflow {
  readonly status: number | null;
  readonly signal: string | null;
  readonly output: string;
  readonly errors: string;
  /** Whether the page below the guard is as it was */
  readonly isIntact: boolean;
}

/** What is below the guard. It is larger than the largest frame. */
const BELOW = Buffer.alloc(1 << 20, 0xa5);

async function overflow(program: string, thread: string, size: string, mode = ''): Promise<Overflow> {
  const file = join(WORK, `below-${thread}-${size}-${mode}`);
  writeFileSync(file, BELOW);
  const child = spawn(program, [thread, size, file, mode], { stdio: ['ignore', 'pipe', 'pipe'] });
  const [output, errors, [status, signal]] = await Promise.all([text(child.stdout), text(child.stderr), once(child, 'close') as Promise<[number | null, string | null]>]);
  return { status, signal, output, errors, isIntact: readFileSync(file).equals(BELOW) };
}

/** Sizes that there have to be among the 40: the least, those around the 16,384 bytes of a guard, and the largest. */
const SIZES = 40;
const NEEDED_SIZES = [16, 16_368, 16_384, 16_400, 32_768, 262_144];

/** The status of a program whose handler ended it at SIGTRAP. */
const TRAPPED = 133;

/** Overflows the stack of the first thread and of another one, with each size of a frame. */
async function checkStack(): Promise<Counts> {
  const problems: string[] = [];
  let checked = 0;
  for (const level of ['O1', 'O3'] as const) {
    const program = await build({ name: 'stack', parts: ['watch.c'], level });
    const sizes = runText(program, []).split('\n');
    if (new Set(sizes).size !== SIZES || !NEEDED_SIZES.every((size) => sizes.includes(String(size)))) throw new Error(`these are not the ${SIZES} sizes of a frame: ${sizes.join(', ')}`);
    const cases = ['first', 'spawned'].flatMap((thread) => sizes.map((size) => ({ thread, size })));
    await inParallel(cases, 4, async ({ thread, size }) => {
      const { status, output, errors, isIntact } = await overflow(program, thread, size);
      const isRight = status === TRAPPED && errors === 'fatal: the stack overflowed\n' && /^guard \d+\n$/.test(output);
      if (!isRight) problems.push(`${level}, ${thread} thread, ${size} bytes: status ${status}, ${JSON.stringify(output + errors)}`);
      if (!isIntact) problems.push(`${level}, ${thread} thread, ${size} bytes: it wrote below the guard`);
      checked++;
    });
    for (const thread of ['first', 'spawned']) {
      if ((await overflow(program, thread, '64', 'control')).isIntact) problems.push(`${level}, ${thread} thread: a write below the guard wasn't seen`);
      // Without a handler, for which macOS writes a crash report. So it isn't done for each size.
      if (!options.real) continue;
      const { signal } = await overflow(program, thread, '64', 'real');
      if (signal !== 'SIGTRAP') problems.push(`${level}, ${thread} thread: it ended by ${signal}, and not by SIGTRAP`);
    }
  }
  if (problems.length > 0) throw new Error(problems.join('. '));
  return { overflows: checked };
}

/** Runs a program that prints lines on what it has, and passes them on as they come. Kills it at a limit, since threads that wait for
 * each other never end. The numbers have to be exact, and macOS counts small blocks of C that are free among those in use for a while, unless
 * this turns off the zone that has them. */
async function runLong(program: string, args: readonly string[], seconds: number): Promise<string> {
  const child = spawn(program, args, { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, MallocNanoZone: '0' } });
  const chunks: string[] = [];
  child.stdout.setEncoding('utf8').on('data', (chunk: string) => {
    process.stdout.write(chunk);
    chunks.push(chunk);
  });
  const errors = text(child.stderr);
  const timer = setTimeout(() => child.kill('SIGKILL'), seconds * 1000);
  const [status, signal]: unknown[] = await once(child, 'close');
  clearTimeout(timer);
  if (status !== 0) throw new Error(`${program} ${args.join(' ')} ended with ${status ?? signal}: ${(await errors).trim() || `it may take ${seconds} s`}`);
  return chunks.join('');
}

async function checkChurn(): Promise<Counts> {
  const starts = countOf('starts', options.starts);
  // It starts tens of thousands in a second, and a tenth of that when the computer is busy.
  const output = await runLong(await build({ name: 'churn', parts: ['usage.c'] }), [String(starts), '60'], 600 + starts / 1000);
  const samples = readUsage(output);
  for (const field of ['busy', 'idle'] as const) console.log(describeChange(samples, field));
  const problem = steadyProblem(samples);
  if (problem !== undefined) throw new Error(problem);
  return { starts: samples.at(-1)?.done ?? 0, samples: samples.length };
}

async function checkSoak(): Promise<Counts> {
  const seconds = countOf('seconds', options.seconds);
  const output = await runLong(await build({ name: 'soak', parts: ['usage.c'] }), [String(seconds), seconds < 600 ? '10' : '60'], seconds + 300);
  const [jobs = 0, messages = 0, updates = 0, names = 0] = (/^done (\d+) (\d+) (\d+) (\d+)$/m.exec(output) ?? []).slice(1).map(Number);
  const samples = readUsage(output);
  const files = new Set(samples.map((sample) => sample.files));
  if (files.size !== 1) throw new Error(`the number of open files changed: ${[...files].join(', ')}`);
  if (Math.min(jobs, messages, updates, names) === 0) throw new Error(`it did ${jobs} jobs, and sent ${messages} messages, updated ${updates} times in a lock and wrote ${names} names, so one of these was never done`);
  return { jobs, messages, 'locked updates': updates, 'written names': names };
}

/** The most that our program may take of the time of the same source from rustc. */
const MOST = 1.25;

/** Runs the program of both compilers in turn. Compares the bits of all runs, and with `--runs` the median times with eight threads. */
async function checkSplit(): Promise<Counts> {
  const own = await build({ name: 'split' });
  const reference = join(WORK, 'split-rustc');
  // In the repository, this is the pinned version.
  const flags = ['--edition', '2024', '-C', 'opt-level=3', '-C', 'overflow-checks=on', '-C', 'codegen-units=1', '-C', 'panic=abort'];
  run('/bin/sh', ['-c', 'cd "$1" && shift && exec rustc "$@"', 'sh', REPOSITORY, ...flags, '-o', reference, join(FOLDER, 'src/split.rs')], { env: { ...process.env, MACOSX_DEPLOYMENT_TARGET: readPins().tools.minimumMacos } });
  const rounds = options.runs === undefined ? 1 : countOf('runs', options.runs);
  const [ours, theirs] = [[], []] as [string[], string[]];
  for (let round = 0; round < rounds; round++) {
    theirs.push(runText(reference, ['9']));
    ours.push(runText(own, ['9']));
  }
  const programs = sameBits([...theirs, ...ours].map(readTimes));
  if (options.runs === undefined) return { programs, runs: 2 * rounds };
  const ratios = medianRatios(ours.map(readTimes), theirs.map(readTimes));
  for (const [name, ratio] of ratios) console.log(`${name} threads: ${ratio.toFixed(2)} of the time of rustc`);
  const slow = [...ratios].filter(([name, ratio]) => name.endsWith(' 8') && !(ratio <= MOST));
  if (slow.length > 0) throw new Error(`more than ${MOST} times as long as rustc: ${slow.map(([name, ratio]) => `${name} threads, ${ratio.toFixed(2)}`).join(', ')}`);
  return { programs, runs: 2 * rounds };
}

async function checkModel(): Promise<Counts> {
  const found = await writeAllowed(Object.keys(REORDERED));
  return { programs: found.size, seen: [...found.values()].flatMap((counts) => [...counts.values()]).reduce((sum, count) => sum + count, 0) };
}

const PARTS: Readonly<Record<string, readonly Step[]>> = {
  atomics: [{ name: 'atomics', check: checkAtomics }],
  stack: [{ name: 'stack', check: checkStack }],
  split: [{ name: 'split', check: checkSplit }],
  churn: [{ name: 'churn', check: checkChurn }],
  soak: [{ name: 'soak', check: checkSoak }],
  litmus: [{ name: 'pipe', check: checkPipe }, { name: 'litmus', check: checkLitmus }],
  model: [{ name: 'model', check: checkModel }],
};

const steps = parts.flatMap((part) => {
  const own = PARTS[part];
  if (own === undefined) throw new Error(`there is no part ${part}. The parts are ${Object.keys(PARTS).join(', ')}`);
  return own;
});
if (steps.length === 0) throw new Error(`usage: node judge/threads/run.ts ${Object.keys(PARTS).join('|')}... [option]...`);
mkdirSync(WORK, { recursive: true });
await runSteps(steps);
