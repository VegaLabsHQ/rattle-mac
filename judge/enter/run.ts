/* Checks programs and libraries whose functions C calls, also on threads that C has started.
 * usage: node judge/enter/run.ts [official|threads|race|library|early|allocator]...
 * With names, it does only these. It needs the toolchain of this worktree. The last line of the output is the result, which `judge/run.ts` reads. */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { inParallel, type Limits, within } from '../../chain/lib/measure.ts';
import { runText } from '../../chain/lib/run.ts';
import { developmentVrc } from '../../chain/toolchain.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { buildProgram, LEVELS, type ProgramRequest } from '../lib/build.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../lib/steps.ts';
import { type Built, layOut, OFFICIAL } from './manifest.ts';

const WORK = join(REPOSITORY, 'build/enter');
const TWINS = join(REPOSITORY, 'judge/suite/twins');
const OWN = import.meta.dirname;

/** How many programs are built and run at once. */
const JOBS = 4;

/** The most that one run of a program may take. With a wrong call it may do anything. */
const LIMITS: Limits = { seconds: 60, bytes: 2 ** 30 };
/** The longest that it may wait for something, or that a build may take. */
const TIMEOUT = 120_000;

const { bin, clang, ld, sdk } = appleTools();

/** How a program ended, and what it wrote. */
interface Ended {
  readonly status: number | null;
  readonly signal: string | null;
  readonly output: string;
  readonly errors: string;
}

async function runToEnd(command: string, words: readonly string[]): Promise<Ended> {
  const child = spawn(command, words, { stdio: ['ignore', 'pipe', 'pipe'], timeout: TIMEOUT, killSignal: 'SIGKILL' });
  const texts = { output: '', errors: '' };
  child.stdout.on('data', (part: Buffer) => (texts.output += part.toString()));
  child.stderr.on('data', (part: Buffer) => (texts.errors += part.toString()));
  const [status, signal]: unknown[] = await once(child, 'close');
  return { status: typeof status === 'number' ? status : null, signal: typeof signal === 'string' ? signal : null, ...texts };
}

/** Expects a program to end with the status 0, and to say nothing of anything wrong. */
async function expectRight(program: string): Promise<void> {
  const [command, ...words] = within(LIMITS);
  const { status, signal, errors } = await runToEnd(command, [...words, program]);
  assert.deepEqual({ status, signal, errors }, { status: 0, signal: null, errors: '' }, program);
}

/** Lays out a program, builds it at both levels, and does something with each. */
async function atBothLevels(built: Built, check: (program: string, level: ProgramRequest['level']) => Promise<void>, prepare: (folder: string) => void = () => {}): Promise<void> {
  const folder = join(WORK, built.name);
  const manifest = layOut(built, folder);
  prepare(folder);
  await inParallel(LEVELS, LEVELS.length, async (level) => {
    const out = join(folder, built.isLibrary === true ? `lib${built.name}-${level}.a` : `${built.name}-${level}`);
    await buildProgram({ manifest, level, out });
    await check(out, level);
  });
}

const official = (name: string): string => join(OFFICIAL, name, 'src/main.rt');

/** The official programs whose functions C calls. The folder of the last has the official file that its twin includes. */
const PROGRAMS: ReadonlyArray<{ readonly built: Built; readonly beside?: string }> = [
  { built: { name: 'callbacks', root: official('callbacks'), uses: ['access'], c: [join(TWINS, 'callbacks_callers.c')] } },
  { built: { name: 'threads', root: official('threads'), beside: ['probes'], c: [join(OFFICIAL, 'probes/probes.c')] } },
  { built: { name: 'wide_results', root: official('wide_results'), c: [join(OFFICIAL, 'wide_results/wide.c')] } },
  { built: { name: 'two_words', root: official('two_words'), c: [join(TWINS, 'two_words_turns.c')] }, beside: join(OFFICIAL, 'two_words/turns.c') },
];

async function checkOfficial(): Promise<Counts> {
  const run = ({ built, beside }: (typeof PROGRAMS)[number]): Promise<void> =>
    atBothLevels(built, (program) => expectRight(program), (folder) => {
      if (beside !== undefined) copyFileSync(beside, join(folder, 'turns.c'));
    });
  await inParallel(PROGRAMS, JOBS / LEVELS.length, run);
  return { programs: PROGRAMS.length };
}

/** The program with threads of its own. Its name is another than that of the official one. */
const THREADS: Built = { name: 'foreign_threads', root: join(OWN, 'threads/main.rt'), uses: ['access'], c: [join(OWN, 'threads/callers.c')] };

/** Sorts, uses thread locals and the heap, and fills stacks on threads that C has started. */
async function checkThreads(): Promise<Counts> {
  await atBothLevels(THREADS, (program) => expectRight(program));
  return { threads: 8 + 1000 + 1, stacks: 40 };
}

/** Does the same but for the stacks with ThreadSanitizer, which ends a program with another status if two threads race. */
async function checkRaces(): Promise<Counts> {
  const folder = join(WORK, 'race');
  const manifest = layOut(THREADS, folder);
  const { status, errors } = await runToEnd(developmentVrc(), ['run', '--manifest', manifest, '--out', join(folder, 'program'), '--sanitize', 'thread', '--', 'no-stacks']);
  assert.equal(status, 0, errors);
  assert.doesNotMatch(errors, /Sanitizer/);
  return { programs: 1 };
}

/** The names that an archive gives to whoever links it. */
function exportsOf(archive: string): string[] {
  const lines = runText(join(bin, 'nm'), ['-gU', archive]).split('\n');
  return lines.flatMap((line) => /^[0-9a-f]{16} [A-Z] _(.+)$/.exec(line)?.[1] ?? []).toSorted();
}

const LIBRARY: Built = { name: 'exporter', root: join(OWN, 'library/lib.rt'), uses: ['access'], beside: ['probes'], c: [join(OFFICIAL, 'probes/probes.c')], isLibrary: true };
const EXPORTS = ['argument_count', 'descend', 'drops', 'keep', 'name_length', 'root_on_a_thread', 'triangle', 'variable_count'];
/** The C programs that use the library: the official one, and one that makes its first calls on two threads at once. */
const MAINS = [join(OFFICIAL, 'library/main.c'), join(OWN, 'library/main.c')];

async function checkLibrary(): Promise<Counts> {
  await atBothLevels(LIBRARY, async (archive, level) => {
    assert.deepEqual(exportsOf(archive), EXPORTS);
    for (const [number, main] of MAINS.entries()) {
      const program = `${archive}-main${number}`;
      const options = ['-isysroot', sdk, `--ld-path=${ld}`, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-I', join(REPOSITORY, 'runtime/test'), '-O1'];
      runText(clang, [...options, main, archive, '-o', program]);
      await expectRight(program);
    }
    // The archive is the same wherever and whenever it is built.
    const again = `${archive}.again`;
    await buildProgram({ manifest: join(WORK, LIBRARY.name, 'vrc.json'), level, out: again });
    assert.ok(readFileSync(again).equals(readFileSync(archive)), `${archive} differs from the one of another build`);
  });
  return { programs: MAINS.length, exports: EXPORTS.length };
}

/** A call from one of C's constructors is a panic, since the program only starts with its `main`. */
async function checkEarly(): Promise<Counts> {
  await atBothLevels({ name: 'early', root: official('early'), c: [join(OFFICIAL, 'early/callers.c')] }, async (program) => {
    const { status, signal, errors } = await runToEnd(program, []);
    assert.deepEqual({ status, signal, errors }, { status: null, signal: 'SIGILL', errors: 'fatal: C called the program before its `main` began\n' });
  });
  return { programs: 1 };
}

/** Only a crate with a `main` gets an allocator that it doesn't name. */
async function checkAllocator(): Promise<Counts> {
  const folder = join(WORK, 'allocator');
  const root = join(WORK, 'allocator.rt');
  writeFileSync(root, readFileSync(LIBRARY.root, 'utf8').replace(/#\[global_allocator\]\nstatic .*;\n/, ''));
  const manifest = layOut({ ...LIBRARY, root }, folder);
  const { status, errors } = await runToEnd(developmentVrc(), ['build', '--manifest', manifest, '--out', join(folder, 'library.a')]);
  assert.equal(status, 1);
  assert.match(errors, /`#\[global_allocator\]`/);
  return { refused: 1 };
}

const STEPS: readonly Step[] = [
  { name: 'official', check: checkOfficial },
  { name: 'threads', check: checkThreads },
  { name: 'race', check: checkRaces },
  { name: 'library', check: checkLibrary },
  { name: 'early', check: checkEarly },
  { name: 'allocator', check: checkAllocator },
];

const asked = process.argv.slice(2);
const steps = STEPS.filter(({ name }) => asked.length === 0 || asked.includes(name));
if (steps.length < asked.length) throw new Error(`usage: node judge/enter/run.ts [${STEPS.map(({ name }) => name).join('|')}]...`);
await runSteps(steps);
