/* Checks that others can compile our IR: Apple's clang and a newer LLVM both take it without a warning, and it becomes objects for
 * platforms that aren't Apple's. The toolchains for Android and for consoles have an LLVM of their own.
 * usage: node judge/ir-spelling/run.ts --seeds LIST [--large]
 * The IR is that of the judge's own programs, with the part of the standard library that they use, and of the random programs of these
 * seeds. With `--large`, that of the program with 200,000 lines (`judge/sample/gen.ts`) is among them. Programs that call C are left out, since `translate` refuses those for the other platforms. Its own tests (`translate/tests/
 * target.rs`) do the same with each operation on each type. This needs the toolchain of this worktree. */
import { execFile } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { parseArgs, promisify } from 'node:util';
import { compileFlags, inBatches } from '../../chain/lib/clang.ts';
import { inParallel, type Limits, within } from '../../chain/lib/measure.ts';
import { KeptObjects } from '../../chain/lib/kept.ts';
import { run } from '../../chain/lib/run.ts';
import { ensureTranslator } from '../../chain/lib/translator.ts';
import { developmentToolchain, LIBRARY_CRATES } from '../../chain/toolchain.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps } from '../lib/steps.ts';
import { countSeeds, generateSeeds, parseSeeds } from '../mir/lib/seeds.ts';
import { ensureTools } from '../mir/lib/tools.ts';
import { SEED, writeSample } from '../sample/gen.ts';
import { compileProgram } from './front-end.ts';
import { oddNumbers } from './spelling.ts';

const USAGE = 'usage: node judge/ir-spelling/run.ts --seeds LIST [--large]';
const WORK = join(REPOSITORY, 'build/ir-spelling');

/** The platform of Apple whose IR both compilers take. */
const HERE = 'aarch64-macos';

/** The others, by the names that `translate` and LLVM have for each. */
const OTHERS: ReadonlyMap<string, string> = new Map([
  ['aarch64-android', 'aarch64-linux-android'],
  ['x86_64-windows', 'x86_64-pc-windows-msvc'],
  ['aarch64-windows', 'aarch64-pc-windows-msvc'],
  ['x86_64-linux', 'x86_64-unknown-linux-gnu'],
  ['x86_64-ps5', 'x86_64-sie-ps5'],
]);

/** The manifests of the judge's programs that call nothing of C. */
const MANIFESTS = ['judge/sample/hello/vrc.json', 'judge/kernels/vrc.json'];

/** How many programs of clang run at once. */
const JOBS = 6;
/** One clang compiles modules one after the other until it has had this much text. */
const BATCH_BYTES = 2 << 20;
/** What one of them may take. */
const LIMITS: Limits = { seconds: 600, bytes: 3 * 2 ** 30 };

/** Nothing else of the environment is passed on. It may name an SDK, which clang would take. */
const ENVIRONMENT = { PATH: '/usr/bin:/bin', TMPDIR: tmpdir() };

/** One way to compile modules, with the platform that they have to be for. */
interface Way {
  readonly name: string;
  readonly target: string;
  readonly clang: string;
  readonly flags: readonly string[];
}

function waysToCompile(): Way[] {
  const llvm = join(homedir(), `.cache/vega/llvm-${readPins().tools.llvm}/bin/clang`);
  // Clang adds a version to the names of some platforms, and would say that the modules have none.
  const plain = ['-O1', '-ffp-contract=off', '-Wno-override-module'];
  // Those of `vrc`, but for what leaves code for the linker.
  const flagsOf = (level: 'O1' | 'O3'): string[] => compileFlags(level).filter((flag) => !flag.startsWith('-flto'));
  const system = `-mmacosx-version-min=${readPins().tools.minimumMacos}`;
  return [
    { name: 'apple-O1', target: HERE, clang: appleTools().clang, flags: [system, ...flagsOf('O1')] },
    { name: 'apple-O3', target: HERE, clang: appleTools().clang, flags: [system, ...flagsOf('O3')] },
    { name: 'llvm-O1', target: HERE, clang: llvm, flags: [system, ...plain] },
    ...[...OTHERS].map(([target, triple]) => ({ name: target, target, clang: llvm, flags: [`--target=${triple}`, ...plain] })),
  ];
}

/** The modules of all programs for a platform. */
const modulesOf = (target: string): string => join(WORK, 'modules', target);

/** The modules of each program, or of all random ones, which are in one folder. */
function modulesIn(folder: string): string[][] {
  const files = (own: string): string[] => readdirSync(own).filter((file) => file.endsWith('.ll')).toSorted().map((file) => join(own, file));
  return readdirSync(folder).toSorted().map((name) => files(join(folder, name)));
}

/** Translates all programs for all platforms. The modules have their debug information, which is spelled in IR too. */
async function translateAll(seeds: string, isLarge: boolean): Promise<Counts> {
  const [toolchain, tools, ranges] = [developmentToolchain(), await ensureTools(), parseSeeds(seeds)];
  const library = LIBRARY_CRATES.map((crate) => join(toolchain.library, `${crate}.bodies`));
  const translator = ensureTranslator();
  const manifests = MANIFESTS.map((file) => join(REPOSITORY, file));
  if (isLarge) {
    const folder = join(WORK, 'large');
    writeSample(folder, SEED);
    manifests.push(join(folder, 'vrc.json'));
  }
  const programs = await inParallel(manifests, 1, async (file) => {
    const out = mkdtempSync(join(WORK, 'bodies-'));
    return compileProgram(toolchain, file, out);
  });
  const random = mkdtempSync(join(WORK, 'seeds-'));
  const refused = ranges.flatMap((range) => generateSeeds(tools, range, random));
  if (refused.length > 0) throw new Error(refused.map(({ name, what }) => `seed ${name}: ${what}`).join('. '));
  const files = readdirSync(random).filter((file) => file.endsWith('.mir')).toSorted().map((file) => join(random, file));
  await inParallel([HERE, ...OTHERS.keys()], JOBS / 2, async (target) => {
    for (const { name, bodies } of programs) run(translator, ['ir', '--target', target, name, join(modulesOf(target), name), ...library, ...bodies]);
    run(translator, ['programs', '--target', target, join(modulesOf(target), 'random'), ...files]);
  });
  return { programs: programs.length + countSeeds(ranges), platforms: 1 + OTHERS.size };
}

function checkSpelling(): Counts {
  // Clang is told of the platform, and would compile the modules for that even if they were for a Mac.
  const isForMac = (file: string): boolean => /^target triple = "[^"]*apple|"target-cpu"="apple/m.test(readFileSync(file, 'utf8'));
  const left = [...OTHERS.keys()].flatMap((target) => modulesIn(modulesOf(target)).flat().filter(isForMac));
  if (left.length > 0) throw new Error(`${left.length} modules for another platform are for one of Apple's. The first is ${left[0]}`);
  const files = modulesIn(modulesOf(HERE)).flat();
  const problems = files.flatMap((file) => oddNumbers(readFileSync(file, 'utf8')).map((what) => `${file}, ${what}`));
  if (problems.length > 0) throw new Error(`${problems.length} numbers are written so that not every LLVM reads them. The first is in ${problems[0]}`);
  return { modules: files.length };
}

/** Compiles all modules in all ways. A compiler may say nothing at all, since a warning here means that it has left something out. */
async function compileAll(): Promise<Counts> {
  const ways = waysToCompile();
  // Two programs have modules with the same name, so no batch has some of both.
  const batches = ways.flatMap((way) =>
    modulesIn(modulesOf(way.target))
      .flatMap((modules) => inBatches(modules.map((path) => ({ path, bytes: statSync(path).size })), BATCH_BYTES))
      .map((files, number) => ({ way, files, folder: join(WORK, 'objects', way.name, String(number)) })),
  );
  const problems: string[] = [];
  let objects = 0;
  await inParallel(batches, JOBS, async ({ way, files, folder }) => {
    mkdirSync(folder, { recursive: true });
    const objectOf = (file: string): string => join(folder, basename(file).replace(/\.ll$/, '.o'));
    const kept = new KeptObjects(way.clang, way.flags, objectOf);
    const left = kept.take(files);
    objects += files.length - left.length;
    if (left.length === 0) return;
    const [command, ...limited] = within(LIMITS);
    // Without this, the program would end this one when it fails.
    const failed = (error: unknown): { stdout: string; stderr: string } => ({ stdout: '', stderr: String(error) });
    const { stdout, stderr } = await promisify(execFile)(command, [...limited, way.clang, ...way.flags, '-c', ...left], { cwd: folder, env: ENVIRONMENT, maxBuffer: Number.POSITIVE_INFINITY }).catch(failed);
    const made = left.filter((file) => existsSync(objectOf(file)));
    objects += made.length;
    if (`${stdout}${stderr}` === '' && made.length === left.length) kept.keep(left);
    else problems.push(`${way.name} made ${made.length} of ${left.length} objects, and said: ${`${stdout}${stderr}`.slice(0, 2000)}`);
  });
  if (problems.length > 0) throw new Error(problems.join('\n'));
  return { ways: ways.length, objects };
}

const { seeds, large } = parseArgs({ options: { seeds: { type: 'string' }, large: { type: 'boolean', default: false } } }).values;
if (seeds === undefined) throw new Error(USAGE);
rmSync(WORK, { recursive: true, force: true });
mkdirSync(WORK, { recursive: true });
await runSteps([
  { name: 'translated', check: () => translateAll(seeds, large) },
  { name: 'spelling', check: checkSpelling },
  { name: 'compiled', check: compileAll },
]);
