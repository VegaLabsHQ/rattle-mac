/* Builds the official compiler that runs on this Mac.
 * usage: node chain/native.ts compiler
 *          makes build/native/compiler/rattle from the reference pack: the official compiler's own MIR becomes machine code
 *        node chain/native.ts first-programs
 *          compares what the toolchain of `chain/patched.ts` makes of the official first programs with the reference pack and their
 *          expected output */
import { spawnSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { constants } from 'node:os';
import { join } from 'node:path';
import { buildProgram, LEVELS, type ProgramRequest } from '../judge/lib/build.ts';
import { ensurePinnedApple } from '../pins/apple.ts';
import { readPins } from '../pins/pins.ts';
import { ensureAntt } from './antt.ts';
import { crateSources, officialCrates } from './crates.ts';
import { ensureProgram } from './lib/cargo.ts';
import { compileModules, compileRuntime, linkProgram } from './lib/clang.ts';
import { asWrittenBy } from './lib/compiler-line.ts';
import { type Cost, describeCost } from './lib/measure.ts';
import { compileToMir } from './lib/mir.ts';
import { ensureTranslator, translateModules } from './lib/translator.ts';
import { ensurePinnedPack } from './pack.ts';
import { developmentToolchain, type ToolchainParts } from './toolchain.ts';

const WORK = join(import.meta.dirname, '../build/native');

/** How a shell counts the exit code of a program that a signal ended. */
const SIGNAL_STATUS = 128;

/** The status of a program that ended in a panic. */
const PANICKED = SIGNAL_STATUS + constants.signals.SIGILL;

/** The longest that a first program may run. Each needs less than a second, unless the computer is busy. */
const TIMEOUT = 10 * 60 * 1000;

function print(costs: Readonly<Record<string, Cost>>): void {
  for (const [step, cost] of Object.entries(costs)) console.log(`${step}: ${describeCost(cost)}`);
}

/** Empties a folder, or makes it. */
function emptyFolder(folder: string): string {
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  return folder;
}

/** Makes the compiler that runs here of a compiler's own MIR: the `.bodies` files that a stage of its build wrote to a folder. It
 * works in another folder, which it makes anew, and leaves the compiler there. A compiler with our patches also writes `.references`
 * files, by which LLVM knows more of the crates without `unsafe`. */
export async function buildNative(stage: string, work: string, hasReferences: boolean): Promise<ToolchainParts> {
  const antt = await ensureAntt();
  const modules = join(emptyFolder(work), 'modules');
  const kinds = ['bodies', ...(hasReferences ? ['references'] : [])];
  const files = kinds.flatMap((kind) => officialCrates(crateSources()).map((crate) => join(stage, `${crate.name}.${kind}`)));
  const costs: Record<string, Cost> = {};
  costs['translate'] = await translateModules(ensureTranslator(), 'rattle', modules, files);
  const compiled = await compileModules(modules, 'O2', join(work, 'objects'));
  costs['compile'] = compiled.cost;
  const runtime = await compileRuntime(join(work, 'runtime'));
  const rattle = join(work, 'rattle');
  costs['link'] = await linkProgram({ name: 'rattle', inputs: [...compiled.objects, ...runtime.objects, antt], level: 'O2', out: rattle });
  print(costs);
  return { rattle, vrc: ensureProgram('vrc'), runtime: runtime.objects, library: stage };
}

/** Builds the official compiler from the reference pack, and first checks every file of that and of the Apple tools. */
export async function buildOfficial(): Promise<ToolchainParts> {
  ensurePinnedApple();
  return buildNative(join(ensurePinnedPack().folder, 'stage5'), join(WORK, 'compiler'), false);
}

/** Runs a program without input. Gives what it printed and how it ended, as a shell says it. */
function runProgram(file: string): { readonly output: string; readonly status: number } {
  const { stdout, status, signal, error } = spawnSync(file, [], { input: '', timeout: TIMEOUT, killSignal: 'SIGKILL', maxBuffer: Number.POSITIVE_INFINITY });
  if (error !== undefined) throw error;
  return { output: stdout.toString('latin1'), status: signal === null ? (status ?? Number.NaN) : SIGNAL_STATUS + constants.signals[signal] };
}

/** Writes a manifest for one of the official first programs into a folder, and gives its path. */
function writeManifest(folder: string, name: string, root: string): string {
  const crate = { name, root, dependencies: ['core', 'std'], edition: 2024, features: [], env: {}, debugAssertions: true, library: false };
  const link = { c: [], frameworks: [], archives: [], bundle: null };
  const manifest = join(folder, `${name}.json`);
  writeFileSync(manifest, JSON.stringify({ format: 1, program: name, target: 'aarch64-macos', minimumSystem: readPins().tools.minimumMacos, crates: [crate], link, axioms: [] }));
  return manifest;
}

/** Builds one of the official first programs at a level and runs it. Gives what is wrong. */
async function tryProgram(name: string, manifest: string, level: ProgramRequest['level'], folder: string): Promise<string[]> {
  const out = manifest.replace(/json$/, level);
  await buildProgram({ manifest, level, out });
  const { output, status } = runProgram(out);
  // The program's own build file says how it ends.
  const expected = readFileSync(join(folder, 'BUILD.bazel'), 'utf8').includes('status = PANICKED') ? PANICKED : 0;
  return [
    ...(output === readFileSync(join(folder, 'expected.txt'), 'latin1') ? [] : [`${name} at ${level}: the output is not that of expected.txt`]),
    ...(status === expected ? [] : [`${name} at ${level}: the status is ${status}, and not ${expected}`]),
  ];
}

/** Compiles, compares, builds and runs all the official first programs. */
async function checkFirstPrograms(): Promise<void> {
  ensurePinnedApple();
  const packed = join(ensurePinnedPack().folder, 'first_programs');
  const work = emptyFolder(join(WORK, 'first-programs'));
  // MIR has the path of its source, so this has the one that the pack was made with.
  symlinkSync(join(crateSources().rattle, 'tests'), join(work, 'tests'));
  const names = readdirSync(packed).map((file) => file.replace(/\.bodies$/, ''));
  const { sourceHash } = readPins().patched;
  const problems: string[] = [];
  for (const name of names) {
    const folder = `tests/first_programs/${name}`;
    const root = `${folder}/src/main.rt`;
    const bodies = join(work, `${name}.bodies`);
    await compileToMir(developmentToolchain(), { name, folder: work, root, bodies });
    const wanted = asWrittenBy(sourceHash, readFileSync(join(packed, `${name}.bodies`)));
    if (!readFileSync(bodies).equals(wanted)) problems.push(`${name}: the .bodies file is not that of the reference pack with the first line of this compiler`);
    const manifest = writeManifest(work, name, root);
    for (const level of LEVELS) problems.push(...(await tryProgram(name, manifest, level, join(work, folder))));
  }
  if (problems.length > 0) throw new Error(problems.join('\n'));
  console.log(`${names.length} first programs give the MIR of the reference pack, and at ${LEVELS.join(' and ')} the output and the status that they should`);
}

if (import.meta.main) {
  const [command, ...args] = process.argv.slice(2);
  if (command === 'compiler' && args.length === 0) console.log((await buildOfficial()).rattle);
  else if (command === 'first-programs' && args.length === 0) await checkFirstPrograms();
  else throw new Error('usage: node chain/native.ts compiler | first-programs');
}
