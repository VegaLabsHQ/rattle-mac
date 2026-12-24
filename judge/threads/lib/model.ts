/* Asks the official interpreter which outcomes the official semantics allows. */
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join } from 'node:path';
import { crateSources, officialCrates } from '../../../chain/crates.ts';
import { inParallel, runMeasured } from '../../../chain/lib/measure.ts';
import { sha256 } from '../../../chain/lib/sha256.ts';
import { developmentToolchain, LIBRARY_CRATES } from '../../../chain/toolchain.ts';
import { readPins } from '../../../pins/pins.ts';
import { isObject, readObject } from '../../lib/json.ts';
import { addCounts, type Allowed, type Outcomes, readOutcomes } from './outcomes.ts';
import { capture, FOLDER, WORK } from './programs.ts';

/** The file with the outcomes that the interpreter has found. */
export const ALLOWED_FILE: string = join(FOLDER, 'allowed.json');

/** The sources that say what the programs are. The harness in `litmus.rs` doesn't. */
const SOURCES = ['shapes.rs', 'pipe.rs'];

/** How often each outcome has to come before a program has been run often enough. An outcome that is as likely as the rarest one
 * found, but that hasn't come, is then one of e^-8 or 0.03%. */
const LEAST = 8;

/** How many seeds a shape may take until then. */
const MOST_SEEDS = 40;

/** The most steps of a run. The longest take about 200 million. */
const MOST_STEPS = 2_000_000_000;

/** Each has the whole library in memory, about 0.2 GB. */
const JOBS = Math.min(8, availableParallelism());

const WHERE = join(WORK, 'model');

/** The options that name interfaces of library crates. */
function uses(library: string, crates: readonly string[]): string[] {
  return crates.flatMap((crate) => ['--interface', join(library, `${crate}.interface`), '--codegen-interface', join(library, `${crate}.codegen-interface`)]);
}

const COMMON = ['--library-crates', LIBRARY_CRATES.join(',')];
const mirOf = (name: string): string => join(WHERE, `${name}.mir`);

/** Compiles the standard library to MIR for the interpreter. */
async function compileLibrary(): Promise<void> {
  const { rattle, library } = developmentToolchain();
  const sources = crateSources();
  rmSync(WHERE, { recursive: true, force: true });
  mkdirSync(WHERE, { recursive: true });
  await inParallel(officialCrates(sources, 'library/std'), JOBS, ({ name, root, dependencies }) =>
    runMeasured(rattle, ['mir', ...COMMON, '--crate-name', name, '--output', mirOf(name), ...uses(library, dependencies), root], { cwd: sources.rattle }),
  );
}

/** Compiles one of our programs for the interpreter to a file with a name. */
async function compileModel(crate: string, name: string, features: readonly string[], env: Readonly<Record<string, string>> = {}): Promise<void> {
  const { rattle, library } = developmentToolchain();
  const options = [...['model', ...features].flatMap((feature) => ['--feature', `${crate}/${feature}`]), ...Object.entries(env).flatMap(([key, value]) => ['--env', `${crate}/${key}=${value}`])];
  const own = ['--crate-name', crate, '--output', mirOf(name), '--cfg-target', 'aarch64-macos', '--edition', `${crate}/2024`, '--no-debug-assertions', crate];
  await runMeasured(rattle, ['mir', ...COMMON, ...own, ...options, ...uses(library, ['core', 'std']), `src/${crate}.rs`], { cwd: FOLDER });
}

/** What came of a run: what the program printed, and how the interpreter says that it ended. */
interface Interpreted {
  readonly output: string;
  readonly end: string;
}

/** Interprets a compiled program with a seed, which decides its schedule and what its atomic accesses read. */
async function interpret(crate: string, name: string, seed: number): Promise<Interpreted> {
  const file = join(WHERE, `${name}-${seed}.end`);
  const words = ['interpret', ...COMMON, '--crate-name', crate, '--output', file, '--seed', String(seed), '--max-interpreted-steps', String(MOST_STEPS)];
  const output = await capture(developmentToolchain().rattle, [...words, ...[...LIBRARY_CRATES, name].map(mirOf)]);
  return { output, end: readFileSync(file, 'utf8').trim() };
}

/** Whether no outcome is rare among those that came. */
const isEnough = (found: Outcomes): boolean => found.size > 0 && [...found.values()].every((counts) => [...counts.values()].every((count) => count >= LEAST));

/** What the outcomes depend on: the official source and the programs. */
function modelKey(): string {
  const { official } = readPins();
  return sha256([JSON.stringify(official), ...SOURCES.map((file) => sha256(readFileSync(join(FOLDER, 'src', file))))].join(' '));
}

/** Runs the programs of all shapes until no outcome is rare among those that came. Throws if one has undefined behavior. */
async function askModel(shapes: readonly string[]): Promise<Outcomes> {
  await inParallel(shapes, JOBS, (shape) => compileModel('litmus', shape, [], { LITMUS_SHAPE: shape }));
  const states = shapes.map((shape) => ({ shape, seeds: 0, found: new Map() as Outcomes }));
  for (;;) {
    const left = states.filter(({ found }) => !isEnough(found));
    if (left.length === 0) return addCounts(states.map(({ found }) => found));
    const rare = left.find(({ seeds }) => seeds >= MOST_SEEDS);
    if (rare !== undefined) throw new Error(`an outcome of ${rare.shape} is still rare after ${rare.seeds} seeds`);
    // Each of them gets one seed, and what is left of the processes goes to them in turn.
    const runs = Array.from({ length: Math.max(left.length, JOBS) }, (_, index) => left[index % left.length]).filter((state) => state !== undefined).map((state) => ({ state, seed: ++state.seeds }));
    await inParallel(runs, JOBS, async ({ state, seed }) => {
      const { output, end } = await interpret('litmus', state.shape, seed);
      if (end !== 'returned 0') throw new Error(`the official interpreter says of ${state.shape}, seed ${seed}: ${end}`);
      state.found = addCounts([state.found, readOutcomes(output)]);
    });
    console.log(states.map(({ shape, seeds, found }) => `${shape} ${seeds}${isEnough(found) ? '' : ` (the rarest came ${Math.min(...[...found.values()].flatMap((counts) => [...counts.values()]))} times)`}`).join(', '));
  }
}

/** Asks the interpreter about all programs and writes what it found, with how often each outcome came. Throws if one has undefined
 * behavior, or if the sources change meanwhile. */
export async function writeAllowed(shapes: readonly string[]): Promise<Outcomes> {
  const key = modelKey();
  await compileLibrary();
  await askAboutPipe();
  const found = await askModel(shapes);
  if (modelKey() !== key) throw new Error('the programs changed while the interpreter ran them. Run this again');
  const programs = [...found].map(([name, counts]) => [name.replace(/\/u32\//, '/'), Object.fromEntries([...counts].toSorted(([one], [other]) => (one < other ? -1 : 1)))]);
  const lines = programs.map(([name, counts]) => `    ${JSON.stringify(name)}: ${JSON.stringify(counts)}`);
  writeFileSync(ALLOWED_FILE, `{\n  "format": 1,\n  "key": ${JSON.stringify(key)},\n  "programs": {\n${lines.join(',\n')}\n  }\n}\n`);
  return found;
}

/** Reads which outcomes each program may have. Throws if the interpreter was asked about others. */
export function readAllowed(): Allowed {
  const { key, programs } = readObject(ALLOWED_FILE);
  if (key !== modelKey()) throw new Error(`${ALLOWED_FILE} is of other programs, or of another official source. Run: node judge/threads/run.ts model`);
  if (!isObject(programs)) throw new Error(`${ALLOWED_FILE} has no programs`);
  return new Map(Object.entries(programs).map(([name, counts]) => {
    if (!isObject(counts)) throw new Error(`${ALLOWED_FILE} has no outcomes for ${name}`);
    return [name, new Set(Object.keys(counts))] as const;
  }));
}

/** Throws unless MIR orders the plain data of `pipe.rs` by `SeqCst` accesses to other words, and not by weaker ones. */
async function askAboutPipe(): Promise<void> {
  await compileModel('pipe', 'pipe-seqcst', []);
  await compileModel('pipe', 'pipe-acqrel', ['paired']);
  for (let seed = 1; seed <= 20; seed++) {
    const [ordered, racing] = [await interpret('pipe', 'pipe-seqcst', seed), await interpret('pipe', 'pipe-acqrel', seed)];
    if (ordered.end !== 'returned 0' || ordered.output !== '4 0\n') throw new Error(`with SeqCst, pipe.rs says ${ordered.output.trim()}, and ends as: ${ordered.end}`);
    if (!racing.end.startsWith('faulted: DataRace')) throw new Error(`with acquire and release, pipe.rs has no data race, but ends as: ${racing.end}`);
  }
}
