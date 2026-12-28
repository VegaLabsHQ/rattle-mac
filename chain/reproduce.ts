/* Has a compiler that runs on this Mac compile the official source, and compares each file with the one that the official build wrote.
 * usage: node chain/reproduce.ts [--jobs COUNT] [--compiler FILE [--other-compiler-line]]
 * Without a FILE it first builds the official compiler from this worktree. The official generator of x86-64 code is in that,
 * unchanged. So a byte that differs from the reference pack shows a fault in `translate/`, in `runtime/` or in how they are built.
 * With `--other-compiler-line`, FILE is the compiler with our patches (`chain/patched.ts`). Then the first line of each file has to
 * name that one, by the hash of its source in `pins/pins.json`, and all else has to be the same. The steps are those of the
 * stages 2 and 5 in the official `bootstrap/steps.sh`. The last line of the output is the result, which `judge/run.ts` reads. */
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { readPins } from '../pins/pins.ts';
import { requireAntt } from './antt.ts';
import { type CrateSources, crateSources, type OfficialCrate, officialCrates } from './crates.ts';
import { officialFolder } from './fetch.ts';
import { asWrittenBy } from './lib/compiler-line.ts';
import { hashOf, keptFile } from './lib/kept.ts';
import { type Cost, describeCost, runMeasured } from './lib/measure.ts';
import { dependenciesFirst } from './lib/order.ts';
import { sha256 } from './lib/sha256.ts';
import { buildOfficial } from './native.ts';
import { ensurePinnedPack, packFolder } from './pack.ts';
import { LIBRARY_CRATES } from './toolchain.ts';

/** A step of the official build. */
export interface OfficialStep {
  /** The file that it writes, by its path in the pack */
  readonly file: string;
  readonly args: readonly string[];
  /** The files that it reads and other steps write */
  readonly reads: readonly string[];
  /** The most memory that it may take */
  readonly bytes: number;
}

/** The folders that are compared. Each has a folder for each stage. */
export interface Folders {
  /** Where the steps write */
  readonly build: string;
  readonly pack: string;
}

/** Something that is wrong with a file. */
export interface Problem {
  readonly file: string;
  readonly what: string;
}

/** How the files that the steps wrote compare with those of the pack. */
export interface Comparison {
  /** The files that are the same */
  readonly right: ReadonlySet<string>;
  /** The files that are wrong though all that they are made of is right, and those that no step writes */
  readonly problems: readonly Problem[];
  /** How many files were not made, since something that they are made of is wrong */
  readonly skipped: number;
}

/** What the last line of the output says. */
export interface Result {
  readonly result: 'pass' | 'fail';
  /** Why it failed */
  readonly reason?: string;
  /** How many files of each stage are the same as in the pack */
  readonly counts: Readonly<Record<string, number>>;
}

/** How a compiler is tested. */
export interface TestOptions {
  /** How many steps run at once */
  readonly jobs: number;
  /** The hash of the source of the compiler, if its files don't have the first lines of the pack */
  readonly hash: string | undefined;
  /** What names the sources that it compiles. Others have another name */
  readonly sources: string;
}

/** What the command line asks for. */
interface Request extends Omit<TestOptions, 'sources'> {
  /** The compiler to test, if it isn't the official one of this worktree */
  readonly compiler: string | undefined;
}

/** The stages whose files the pack has. The slow compiler of stage 1 wrote stage 2, and the finished compiler wrote stage 5. */
const STAGES = ['stage2', 'stage5'] as const;

type Stage = (typeof STAGES)[number];

const WORK = join(import.meta.dirname, '../build/reproduce');

/** The folders of the official `rattle/` that sources are read from. */
const SOURCES = ['compiler', 'library', 'logic', 'tests'];

/** The crate that calls the proof checker. What it calls is written as a file of its own, for cargo to compile. */
const PROVER = 'antt';

/** What the official build guides the optimizer with. */
const PROFILE = 'compiler/cli/rattle/profile.txt';

// A compiler with a fault may never end, and take all memory that it can get. This computer shares its memory with other work.

/** The most processor time that a step may take. None needs more than 52 s. */
const SECONDS = 900;

/** The most memory for a step that reads the source of a crate. None needs more than 0.18 GB. */
const SOURCE_BYTES = 384 * 2 ** 20;

/** The most memory for a step that reads many crates. None needs more than 0.52 GB. */
const CRATES_BYTES = 768 * 2 ** 20;

/** The most memory for all steps that run at once. */
const MEMORY = 6 * 2 ** 30;

/** Where the steps find each other's files, from the folder that they run in. */
function built(files: readonly string[]): string[] {
  return files.map((file) => `build/${file}`);
}

function step(file: string, crate: string, kind: string, bytes: number, reads: readonly string[], args: readonly string[]): OfficialStep {
  return { file, reads, bytes, args: [kind, '--library-crates', LIBRARY_CRATES.join(','), '--crate-name', crate, '--output', `build/${file}`, ...args] };
}

/** A step that reads the source of a crate, and the interfaces of those that it uses directly. */
function sourceStep(stage: Stage, { name, root, dependencies }: OfficialCrate, kind: string, options: readonly string[] = []): OfficialStep {
  const interfaces = dependencies.map((crate) => [`${stage}/${crate}.interface`, `${stage}/${crate}.codegen-interface`] as const);
  const below = interfaces.flatMap(([items, layouts]) => ['--interface', `build/${items}`, '--codegen-interface', `build/${layouts}`]);
  return step(`${stage}/${name}.${kind}`, name, kind, SOURCE_BYTES, interfaces.flat(), [...below, ...options, root]);
}

/** The steps that write the two stages. The image is what the official linker made of the proof checker and libc. */
export function officialSteps(crates: readonly OfficialCrate[], image: string): OfficialStep[] {
  const byName = new Map(crates.map((crate) => [crate.name, crate]));
  const dependenciesOf = (name: string): readonly string[] => {
    const crate = byName.get(name);
    if (crate === undefined) throw new Error(`there is no crate ${name}`);
    return crate.dependencies;
  };
  const objects = crates.map(({ name }) => `stage5/${name}.object`).toSorted();
  return [
    ...crates.flatMap((crate) => [
      sourceStep('stage2', crate, 'interface'),
      sourceStep('stage2', crate, 'codegen-interface'),
      sourceStep('stage2', crate, 'object', ['--baseline']),
    ]),
    ...crates.filter(({ name }) => name === PROVER).map((crate) => sourceStep('stage2', crate, 'shims')),
    ...crates.flatMap((crate) => ['interface', 'codegen-interface', 'bodies'].map((kind) => sourceStep('stage5', crate, kind))),
    ...crates.map(({ name }) => {
      // A crate may inline any function below it. Those crates are in the order in which it reaches them.
      const below = dependenciesFirst([name], dependenciesOf).slice(0, -1);
      const bodies = [name, ...below].map((crate) => `stage5/${crate}.bodies`);
      return step(`stage5/${name}.object`, name, 'object', CRATES_BYTES, bodies, ['-O3', '--profile', PROFILE, ...built(bodies)]);
    }),
    step('stage5/rattle', 'rattle', 'link', CRATES_BYTES, objects, ['--unproved', '--image', image, ...built(objects)]),
  ];
}

/** Makes the folder that the steps run in, and gives it. There each source has its path of the official build, since MIR has that too. */
export function layOut(work: string, { rattle, generated }: CrateSources = crateSources()): string {
  const folder = join(work, 'rattle');
  rmSync(work, { recursive: true, force: true });
  for (const stage of STAGES) mkdirSync(join(folder, 'build', stage), { recursive: true });
  for (const source of SOURCES) symlinkSync(join(rattle, source), join(folder, source));
  symlinkSync(generated, join(folder, 'build/compiler'));
  symlinkSync(join(officialFolder(), 'antt'), join(work, 'antt'));
  return folder;
}

/** The options of a step that are followed by a file that it writes. */
const WRITING = new Set(['--output', '--references-output']);

/** Runs a step with a compiler, in the folder that `layOut` made of sources that this names. If the same compiler has made the same step
 * before, and that was kept, this takes no time. */
export async function runStep(rattle: string, cwd: string, { args, bytes, reads }: OfficialStep, sources: string): Promise<Cost> {
  const written = args.filter((_, index) => WRITING.has(args[index - 1] ?? '')).map((file) => join(cwd, file));
  const inputs = [rattle, ...[...built(reads), ...args.filter((it) => it === PROFILE)].map((file) => join(cwd, file))].map(hashOf);
  const files = written.map((file, index) => ({ file, kept: keptFile(['step', sources, String(index), ...args, ...inputs], []) }));
  if (files.length > 0 && files.every(({ file, kept }) => kept?.take(file) ?? false)) return { seconds: 0, bytes: 0 };
  const cost = await runMeasured(rattle, args, { cwd, limits: { seconds: SECONDS, bytes }, isQuiet: true });
  for (const { file, kept } of files) kept?.keep(file);
  return cost;
}

/** Says how a file differs from the one of the pack, or from that as another compiler would write it. Gives nothing if it is the same. */
function differenceOf(own: string, packed: string, hash: string | undefined): string | undefined {
  if (!existsSync(own)) return 'is missing';
  const official = readFileSync(packed);
  const [bytes, wanted] = [readFileSync(own), hash === undefined ? official : asWrittenBy(hash, official)];
  if (bytes.equals(wanted)) return undefined;
  const first = bytes.findIndex((byte, index) => byte !== wanted[index]);
  return `differs from byte ${first === -1 ? bytes.length : first} on. It has ${bytes.length} bytes, and the pack's has ${wanted.length}`;
}

/** Runs steps side by side, at most `jobs` at once, and no more than there is memory for if each takes all that it may. A step runs
 * once all files that it reads are right. `makes` runs one and tells whether its file is right. Gives those that are. */
export async function runSteps(steps: readonly OfficialStep[], jobs: number, makes: (step: OfficialStep) => Promise<boolean>): Promise<Set<string>> {
  const right = new Set<string>();
  const waiting = new Set(steps);
  const running = new Map<OfficialStep, Promise<readonly [step: OfficialStep, isRight: boolean]>>();
  let free = MEMORY;
  for (;;) {
    for (const next of waiting) {
      if (running.size >= jobs) break;
      if (next.bytes > free || !next.reads.every((file) => right.has(file))) continue;
      waiting.delete(next);
      free -= next.bytes;
      running.set(next, makes(next).then((isRight) => [next, isRight] as const));
    }
    if (running.size === 0) return right;
    const [ended, isRight] = await Promise.race(running.values());
    running.delete(ended);
    free += ended.bytes;
    if (isRight) right.add(ended.file);
  }
}

/** Has each step write its file and compares that with the pack's. A step runs only if all that it reads is right. So each problem
 * is one that no other explains. A `hash` is that of the compiler that writes them, if it is another than the pack's. */
export async function compareSteps(steps: readonly OfficialStep[], jobs: number, { build, pack }: Folders, run: (step: OfficialStep) => Promise<void>, hash?: string): Promise<Comparison> {
  const wrong = new Map<string, string>();
  const right = await runSteps(steps, jobs, async (it) => {
    const what = await run(it).then(
      () => differenceOf(join(build, it.file), join(pack, it.file), hash),
      (error: unknown) => `can't be made. ${String(error)}`,
    );
    if (what !== undefined) wrong.set(it.file, what);
    return what === undefined;
  });
  const files = steps.map((it) => it.file);
  const skipped = files.length - right.size - wrong.size;
  if (skipped > 0 && wrong.size === 0) throw new Error(`${skipped} steps read files that no step writes`);
  const found = STAGES.flatMap((stage) => readdirSync(join(build, stage)).map((name) => `${stage}/${name}`));
  const others = found.filter((file) => !files.includes(file)).map((file) => ({ file, what: 'is written by no step of the official build' }));
  // They ended in any order, and are told in that of the build.
  const problems = files.flatMap((file) => {
    const what = wrong.get(file);
    return what === undefined ? [] : [{ file, what }];
  });
  return { right, problems: [...problems, ...others], skipped };
}

function countOf(files: Iterable<string>, stage: Stage): number {
  return [...files].filter((file) => file.startsWith(`${stage}/`)).length;
}

/** Says for a reader how the files compare, and gives the result. */
export function resultOf(steps: readonly OfficialStep[], { right, problems, skipped }: Comparison): { readonly lines: readonly string[]; readonly result: Result } {
  const files = steps.map((it) => it.file);
  const counts = Object.fromEntries(STAGES.map((stage) => [stage, countOf(right, stage)]));
  const lines = [
    ...problems.map(({ file, what }) => `${file} ${what}`),
    ...(skipped > 0 ? [`${skipped} files were not made, since they are made of these`] : []),
    STAGES.filter((stage) => countOf(files, stage) > 0).map((stage) => `${stage} ${counts[stage]}/${countOf(files, stage)}`).join(', '),
  ];
  const [first] = problems;
  if (first === undefined) return { lines, result: { result: 'pass', counts } };
  return { lines, result: { result: 'fail', reason: `${problems.length} files are wrong, the first is ${first.file}`, counts } };
}

/** Has a compiler run steps in a folder of `layOut`, and compares each file with the pack's. Prints how they compare, and gives the
 * result. */
export async function compareWith(rattle: string, cwd: string, steps: readonly OfficialStep[], { jobs, hash, sources }: TestOptions): Promise<Result> {
  const build = join(cwd, 'build');
  const costs: Cost[] = [];
  const start = performance.now();
  const run = async (it: OfficialStep): Promise<void> => void costs.push(await runStep(rattle, cwd, it, sources));
  const comparison = await compareSteps(steps, jobs, { build, pack: packFolder() }, run, hash);
  // This is without the steps that failed.
  const largest = Math.max(0, ...costs.map((cost) => cost.bytes));
  console.log(`the steps took ${describeCost({ seconds: (performance.now() - start) / 1000, bytes: largest })} in the largest process`);
  const { lines, result } = resultOf(steps, comparison);
  console.log(lines.join('\n'));
  if (result.result !== 'pass') console.log(`the files are in ${build}`);
  return result;
}

/** Builds the official compiler, unless that would take longer than the judge gives this. */
async function buildTested(): Promise<string> {
  requireAntt();
  const { rattle } = await buildOfficial();
  return rattle;
}

/** Has a compiler run all the steps, by default the official one of this worktree. */
async function reproduce({ compiler, ...options }: Request): Promise<Result> {
  const rattle = compiler ?? (await buildTested());
  const steps = officialSteps(officialCrates(crateSources()), join(ensurePinnedPack().folder, 'image'));
  const cwd = layOut(WORK);
  const result = await compareWith(rattle, cwd, steps, { ...options, sources: [officialFolder(), packFolder()].map((folder) => basename(folder)).join(' ') });
  if (result.result === 'pass') {
    console.log(`the linked compiler has SHA-256 ${sha256(readFileSync(join(cwd, 'build/stage5/rattle')))}`);
    rmSync(WORK, { recursive: true });
  }
  return result;
}

/** Reads the option that says how many steps run at once. By default there is one for each core. */
export function readJobs(jobs: string = String(availableParallelism())): number {
  if (!/^[1-9]\d*$/.test(jobs)) throw new Error(`--jobs must be a whole number above 0: ${jobs}`);
  return Number(jobs);
}

function readRequest(): Request {
  const { values } = parseArgs({ options: { jobs: { type: 'string' }, compiler: { type: 'string' }, 'other-compiler-line': { type: 'boolean', default: false } } });
  const { compiler, 'other-compiler-line': isOther } = values;
  if (isOther && compiler === undefined) throw new Error('--other-compiler-line needs a --compiler, since the one that this builds writes the line of the pack');
  return { jobs: readJobs(values.jobs), compiler: compiler === undefined ? undefined : resolve(compiler), hash: isOther ? readPins().patched.sourceHash : undefined };
}

if (import.meta.main) {
  const result = await reproduce(readRequest()).catch((error: unknown): Result => {
    console.error(error);
    return { result: 'fail', reason: String(error), counts: {} };
  });
  console.log(JSON.stringify(result));
  process.exitCode = result.result === 'pass' ? 0 : 1;
}
