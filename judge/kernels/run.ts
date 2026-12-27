/* Builds the kernels with rustc and with our compiler, and compares their results and their times.
 * usage: node judge/kernels/run.ts --checksums        runs each build once, and only compares the checksums
 *        node judge/kernels/run.ts --rounds COUNT     also measures: two series of this many runs of each build
 * Both also look at what `translate` makes of checked sums and differences. It needs the toolchain of this worktree. Only the
 * checksums and that decide the result. The times of a measurement go to `results/<date>.json`, and `README.md` says what they mean. */
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { cpus, homedir, loadavg, totalmem } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { runMeasured } from '../../chain/lib/measure.ts';
import { compileInterface, compileToMir, type CrateInterface } from '../../chain/lib/mir.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { ensureTranslator, translateModules } from '../../chain/lib/translator.ts';
import { developmentRuntime, developmentToolchain, LIBRARY_CRATES } from '../../chain/toolchain.ts';
import { appleTools } from '../../pins/apple.ts';
import { PINS_FILE, readPins } from '../../pins/pins.ts';
import { buildProgram } from '../lib/build.ts';
import { isObject, readObject } from '../lib/json.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps } from '../lib/steps.ts';
import { compareChecksums, geometricMean, ratio, readRun, type Run, type Runs, sumUp, type Times, unsteady } from './times.ts';

const FOLDER = import.meta.dirname;
const WORK = join(REPOSITORY, 'build/kernels');
const MANIFEST = join(FOLDER, 'vrc.json');

/** How many operations `src/checked.rs` has: a sum and a difference of ten types. */
const CHECKED = 20;

/** The build that the others are compared with. Our compiler has no part in it. */
const REFERENCE = 'rustc';
/** Those of our compiler. The first is what a release gets. */
const OWN = ['apple-O3', 'apple-O1', 'llvm-O3'] as const;
type Build = typeof REFERENCE | (typeof OWN)[number];
const BUILDS: readonly Build[] = [REFERENCE, ...OWN];

/** A release with checks of overflow, as Rattle has them, and an abort on panics. */
const RUSTC_FLAGS = ['--edition', '2024', '-C', 'opt-level=3', '-C', 'overflow-checks=on', '-C', 'codegen-units=1', '-C', 'panic=abort', '--check-cfg', 'cfg(feature, values("rattle"))'];

/** A run counts only if all other programs together kept at most this many cores busy before and during it. With more, the clock is
 * slower and the caches are shared, which changes each kernel by another amount. */
const MOST_BUSY = 2;
/** How long to look at the cores before a run, in milliseconds. */
const LOOK = 300;
/** How long to keep a core busy after that, in milliseconds. A core that has rested runs at a low clock for a while, and the first
 * kernels, which are short, would be over before it is up. */
const WARM_UP = 100;
/** How long a measurement may wait for such moments in all. */
const MOST_WAITING = 2 * 60 * 60 * 1000;

const programOf = (build: Build): string => join(WORK, build);

/** A crate of a program, as its `vrc.json` has it. */
interface Crate {
  readonly name: string;
  readonly root: string;
  readonly dependencies: readonly string[];
  readonly features: readonly string[];
}

/** The crates of the kernels, each after those that it uses. The last one is the program. */
function readCrates(): Crate[] {
  const { crates } = readObject(MANIFEST);
  if (!Array.isArray(crates)) throw new Error(`${MANIFEST} has no crates`);
  return crates.map((crate) => {
    const texts = (value: unknown): string[] => {
      if (!Array.isArray(value)) throw new Error(`${MANIFEST} has a crate without a list`);
      return value.map(String);
    };
    if (!isObject(crate)) throw new Error(`${MANIFEST} has a crate that isn't an object`);
    return { name: String(crate['name']), root: String(crate['root']), dependencies: texts(crate['dependencies']), features: texts(crate['features']) };
  });
}

const isLibraryCrate = (name: string): boolean => LIBRARY_CRATES.some((crate) => crate === name);

function llvmClang(): string {
  const { tools } = readObject(PINS_FILE);
  if (!isObject(tools) || typeof tools['llvm'] !== 'string') throw new Error(`${PINS_FILE} has no version of LLVM`);
  return join(homedir(), `.cache/vega/llvm-${tools['llvm']}/bin/clang`);
}

function buildWithRustc(): void {
  const env = { ...process.env, MACOSX_DEPLOYMENT_TARGET: readPins().tools.minimumMacos };
  const crates = readCrates();
  const libraryOf = (name: string): string => join(WORK, `lib${name}.rlib`);
  for (const { name, root, dependencies } of crates) {
    const isProgram = name === crates.at(-1)?.name;
    const uses = dependencies.filter((it) => !isLibraryCrate(it)).flatMap((it) => ['--extern', `${it}=${libraryOf(it)}`]);
    const output = isProgram ? programOf(REFERENCE) : libraryOf(name);
    const flags = [...RUSTC_FLAGS, '--crate-name', name, '--crate-type', isProgram ? 'bin' : 'rlib', ...uses, '-L', WORK, '-o', output];
    // In the repository, this is the pinned version.
    run('/bin/sh', ['-c', 'cd "$1" && shift && exec rustc "$@"', 'sh', REPOSITORY, ...flags, join(FOLDER, root)], { env });
  }
}

/** The flags with which `vrc` compiles and links a release. */
function releaseFlags(): string[] {
  const file = join(REPOSITORY, 'vrc/config/profile.json');
  const profile = readObject(file);
  return ['all', 'release'].flatMap((part) => {
    const flags = profile[part];
    if (!isObject(flags) || !Array.isArray(flags['compile']) || !Array.isArray(flags['link'])) throw new Error(`${file} has no flags for ${part}`);
    return [...flags['compile'], ...flags['link']].map(String);
  });
}

/** Translates a program of these crates in this folder, and gives its modules, which go to a folder of its own. */
async function modulesOf(crates: readonly Crate[]): Promise<string[]> {
  const toolchain = developmentToolchain();
  const program = crates.at(-1)?.name ?? '';
  const modules = join(WORK, `${program}-modules`);
  mkdirSync(WORK, { recursive: true });
  rmSync(modules, { recursive: true, force: true });
  const [written, interfaces]: [string[], Map<string, CrateInterface>] = [[], new Map()];
  for (const { name, root, dependencies, features } of crates) {
    const named = features.flatMap((feature) => ['--feature', `${name}/${feature}`]);
    const request = {
      ...{ name, folder: FOLDER, root, library: dependencies.filter(isLibraryCrate) },
      crates: [...interfaces].filter(([it]) => dependencies.includes(it)).map(([, files]) => files),
      options: ['--cfg-target', 'aarch64-macos', '--edition', `${name}/2024`, ...named, '--no-debug-assertions', name],
    };
    const [bodies, references] = [join(WORK, `${name}.bodies`), join(WORK, `${name}.references`)];
    const files = { types: join(WORK, `${name}.rti`), layouts: join(WORK, `${name}.rtc`) };
    await compileToMir(toolchain, { ...request, bodies, references });
    written.push(bodies, references);
    if (name !== program) await compileInterface(toolchain, request, files);
    interfaces.set(name, files);
  }
  await translateModules(ensureTranslator(), program, modules, [...LIBRARY_CRATES.map((crate) => join(toolchain.library, `${crate}.bodies`)), ...written]);
  return readdirSync(modules).filter((file) => file.endsWith('.ll')).toSorted().map((file) => join(modules, file));
}

/** Throws unless `translate` knows the statements that the compiler writes for checked sums and differences. If it doesn't, the code
 * is still right, but slower, and no other test sees that: those of `translate` have written the statements by hand. */
async function checkFolds(): Promise<Counts> {
  const text = (await modulesOf([{ name: 'checked', root: 'src/checked.rs', dependencies: ['core', 'std'], features: [] }])).map((file) => readFileSync(file, 'utf8')).join('\n');
  const functions = [...text.matchAll(/^define .*checked::(sum|difference)_([iu])\w+"\([^]*?^\}$/gm)];
  if (functions.length !== CHECKED) throw new Error(`the program has ${functions.length} checked operations, and not ${CHECKED}`);
  // `translate/README.md` says why an unsigned difference isn't folded.
  const isRight = ([body, operation, sign]: RegExpExecArray): boolean => body.includes('.with.overflow.') === (sign === 'i' || operation === 'sum');
  const wrong = functions.filter((it) => !isRight(it)).map(([, operation, sign]) => `${operation} of ${sign}`);
  if (wrong.length > 0) throw new Error(`translate doesn't fold these as it should: ${[...new Set(wrong)].join(', ')}`);
  return { operations: functions.length };
}

/** Builds the same modules with the newer LLVM, which `vrc` doesn't use. Its clang hands its own LLVM to the linker too. */
async function buildWithLlvm(): Promise<void> {
  const files = await modulesOf(readCrates());
  const { sdk, ld } = appleTools();
  const common = ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, `--ld-path=${ld}`];
  await runMeasured(llvmClang(), [...common, ...releaseFlags(), ...files, ...developmentRuntime(), '-o', programOf('llvm-O3')], { cwd: WORK });
}

async function buildAll(): Promise<Counts> {
  // Then no build of an earlier source is left if one fails.
  rmSync(WORK, { recursive: true, force: true });
  mkdirSync(WORK, { recursive: true });
  buildWithRustc();
  await buildProgram({ manifest: MANIFEST, level: 'O3', out: programOf('apple-O3') });
  await buildProgram({ manifest: MANIFEST, level: 'O1', out: programOf('apple-O1') });
  await buildWithLlvm();
  return { programs: BUILDS.length };
}

function runBuild(build: Build): Run {
  return readRun(runText(programOf(build), []));
}

/** Starts to count how many cores are busy. The function that it gives tells the mean since then. */
function watchCores(): () => number {
  const read = (): { readonly busy: number; readonly all: number }[] =>
    cpus().map(({ times: { user, nice, sys, irq, idle } }) => ({ busy: user + nice + sys + irq, all: user + nice + sys + irq + idle }));
  const start = read();
  return () => {
    const shares = read().map(({ busy, all }, core) => {
      const before = start[core] ?? { busy: 0, all: 0 };
      return all > before.all ? (busy - before.busy) / (all - before.all) : 0;
    });
    return shares.reduce((sum, share) => sum + share, 0);
  };
}

/** Computes for this many milliseconds. */
function stayBusy(length: number): void {
  const end = performance.now() + length;
  while (performance.now() < end);
}

/** Runs builds while the computer does little else. */
class QuietRunner {
  readonly #deadline = performance.now() + MOST_WAITING;
  readonly #others: number[] = [];

  /** The mean number of cores that other programs kept busy during the runs that count. */
  get others(): number {
    return this.#others.reduce((sum, one) => sum + one, 0) / this.#others.length;
  }

  /** Waits for a quiet moment and runs a build. If others have started meanwhile, that run doesn't count, whatever its times are. */
  async run(build: Build): Promise<Run> {
    for (;;) {
      if (performance.now() > this.#deadline) throw new Error(`other programs kept more than ${MOST_BUSY} cores busy for too long`);
      const before = watchCores();
      await sleep(LOOK);
      if (before() > MOST_BUSY) continue;
      stayBusy(WARM_UP);
      const during = watchCores();
      const run = runBuild(build);
      // One core is that of the run.
      const others = Math.max(0, during() - 1);
      if (others > MOST_BUSY) continue;
      this.#others.push(others);
      return run;
    }
  }
}

/** Runs all builds in turn, so that whatever else the computer does meets each of them. */
async function runRounds(rounds: number, runner: QuietRunner): Promise<Runs> {
  const runs = new Map<Build, Run[]>(BUILDS.map((build) => [build, []]));
  for (let round = 1; round <= rounds; round++) {
    for (const [build, own] of runs) own.push(await runner.run(build));
    console.log(`round ${round} of ${rounds}`);
  }
  return runs;
}

/** Throws if the results of a build are not those of rustc. */
function requireSame(runs: Runs): Counts {
  const problems = compareChecksums(runs, REFERENCE);
  if (problems.length > 0) throw new Error(problems.join('. '));
  return { kernels: runs.get(REFERENCE)?.[0]?.size ?? 0, runs: [...runs.values()].flat().length };
}

/** Two series, and what else the computer did. */
interface Measurement {
  readonly times: Times;
  /** The mean number of cores that other programs kept busy */
  readonly others: number;
  /** The mean number of programs that wanted to run in the last minute of the measurement */
  readonly load: number;
  readonly counts: Counts;
}

async function measure(rounds: number): Promise<Measurement> {
  const runner = new QuietRunner();
  const [first, second] = [await runRounds(rounds, runner), await runRounds(rounds, runner)];
  const counts = requireSame(new Map([...first].map(([build, runs]) => [build, [...runs, ...(second.get(build) ?? [])]])));
  return { times: sumUp(first, second), others: runner.others, load: loadavg()[0] ?? Number.NaN, counts };
}

/** Measures, and once more from the start if a time isn't steady. */
async function measureSteadily(rounds: number): Promise<Measurement> {
  const first = await measure(rounds);
  const problems = unsteady(first.times);
  if (problems.length === 0) return first;
  console.log(`these times are not steady, so all are measured again: ${problems.join(', ')}`);
  return measure(rounds);
}

/** The first line of what a compiler says of its version. */
function versionOf(command: string, argument: string): string {
  return runText('/bin/sh', ['-c', 'cd "$1" && exec "$2" "$3"', 'sh', REPOSITORY, command, argument]).split('\n')[0] ?? '';
}

function describeComputer(): Readonly<Record<string, string | number>> {
  return { processor: cpus()[0]?.model ?? '', cores: cpus().length, gigabytes: Math.round(totalmem() / 2 ** 30), macos: runText('/usr/bin/sw_vers', ['-productVersion']) };
}

/** The date here, as `YYYY-MM-DD`. */
function today(): string {
  const now = new Date();
  return [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((part) => String(part).padStart(2, '0')).join('-');
}

/** Prints a table, and writes the same with all that the times depend on to a file. */
function report({ times, others, load, counts }: Measurement, rounds: number): Counts {
  const fixed = (value: number | undefined, digits: number): string => value?.toFixed(digits) ?? '-';
  const ratios = new Map(OWN.map((build) => [build, [...times.keys()].map((name) => ratio(times, name, build, REFERENCE))]));
  const means = new Map([...ratios].map(([build, all]) => [build, geometricMean(all.filter((one) => one !== undefined))]));
  const row = (cells: readonly string[]): string => `| ${cells.join(' | ')} |`;
  const lines = [...times].map(([name, builds], index) =>
    row([
      name,
      ...BUILDS.map((build) => fixed((builds.get(build)?.nanoseconds ?? Number.NaN) / 1e6, 3)),
      ...OWN.map((build) => fixed(ratios.get(build)?.[index], 2)),
      `${fixed(100 * Math.max(...[...builds.values()].map(({ spread }) => spread)), 1)}%`,
    ]),
  );
  const head = ['kernel', ...BUILDS.map((build) => `${build}, ms`), ...OWN.map((build) => `${build} / ${REFERENCE}`), 'largest spread'];
  const last = row(['geometric mean', ...BUILDS.map(() => ''), ...OWN.map((build) => fixed(means.get(build), 2)), '']);
  console.log(['', row(head), row(head.map(() => '---')), ...lines, last, ''].join('\n'));
  const left = unsteady(times);
  if (left.length > 0) console.log(`not steady, so without a ratio: ${left.join(', ')}`);
  const file = join(FOLDER, 'results', `${today()}.json`);
  const versions = { rustc: versionOf('rustc', '--version'), apple: versionOf(appleTools().clang, '--version'), llvm: versionOf(llvmClang(), '--version') };
  const kernels = Object.fromEntries([...times].map(([name, builds]) => [name, Object.fromEntries([...builds].map(([build, { nanoseconds, spread }]) => [build, { nanoseconds, spread: Number(spread.toFixed(4)) }]))]));
  const result = {
    format: 1,
    date: today(),
    computer: describeComputer(),
    otherBusyCores: Number(others.toFixed(2)),
    load: Number(load.toFixed(1)),
    versions,
    rounds,
    geometricMeans: Object.fromEntries([...means].map(([build, mean]) => [build, mean === undefined ? null : Number(mean.toFixed(3))])),
    kernels,
  };
  mkdirSync(join(FOLDER, 'results'), { recursive: true });
  writeFileSync(file, `${JSON.stringify(result, null, 2)}\n`);
  console.log(`written to ${file}`);
  return { ...counts, unsteady: left.length };
}

const { checksums = false, rounds: asked } = parseArgs({ options: { checksums: { type: 'boolean' }, rounds: { type: 'string' } } }).values;
if (checksums === (asked !== undefined) || (asked !== undefined && !/^[1-9]\d*$/.test(asked))) throw new Error('usage: node judge/kernels/run.ts --checksums | --rounds COUNT');
const rounds = Number(asked);
await runSteps([
  { name: 'builds', check: buildAll },
  { name: 'folds', check: checkFolds },
  checksums ? { name: 'checksums', check: () => requireSame(new Map(BUILDS.map((build) => [build, [runBuild(build)]]))) } : { name: 'times', check: async () => report(await measureSteadily(rounds), rounds) },
]);
