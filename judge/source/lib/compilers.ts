/* Has rustc and our compiler check and build a program, whose sources are in a folder. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join, relative } from 'node:path';
import { text } from 'node:stream/consumers';
import { type Limits, runMeasured, within } from '../../../chain/lib/measure.ts';
import { runText } from '../../../chain/lib/run.ts';
import { LIBRARY_CRATES, type Toolchain } from '../../../chain/toolchain.ts';
import { buildProgram, LEVELS } from '../../lib/build.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { readRattle, readRustc, type Refusals } from '../blank.ts';

/** How rustc builds a program: without optimizing, and as for a release. */
export const RUST_LEVELS = ['rustc-O0', 'rustc-O3'] as const;
export type RustLevel = (typeof RUST_LEVELS)[number];

/** How our compiler does. */
export const RATTLE_LEVELS = LEVELS;
export type RattleLevel = (typeof RATTLE_LEVELS)[number];

/** What one compiler may take for one program. The largest need 1 GB. */
const COMPILER_LIMITS: Limits = { seconds: 300, bytes: 2 * 2 ** 30 };

/** A crate of a program. */
export interface Crate {
  readonly name: string;
  /** Its root module, from the folder of the program: the one for rustc, and the one for our compiler */
  readonly rust: string;
  readonly rattle: string;
  /** The crates of the program that it uses, each after those that it uses itself */
  readonly dependencies: readonly string[];
  /** The crates of the standard library that it names */
  readonly library: readonly string[];
  readonly edition: number;
  readonly features: readonly string[];
  readonly env: Readonly<Record<string, string>>;
  readonly debugAssertions: boolean;
  /** Whether only rustc compiles it. The other crates call its functions with the C ABI, or through the shims that our compiler writes */
  readonly isForeign: boolean;
}

/** A program to build. */
export interface Builds {
  readonly folder: string;
  /** Its crates, each after those that it uses. The last one has `main` */
  readonly crates: readonly Crate[];
  /** Those whose sources stay the same while the others change, so that rustc compiles them only once */
  readonly settled: readonly string[];
  /** Our compiler, and the folder of what it keeps */
  readonly toolchain: Toolchain;
  readonly vrc: string;
  readonly store: string;
  /** The object that is linked into all programs, and its source */
  readonly end: { readonly object: string; readonly source: string };
}

/** What a compiler refuses, and in which crate. */
export interface Refused {
  readonly crate: string;
  readonly refusals: Refusals;
}

/** How a compiler has ended. */
interface Ended {
  readonly isGood: boolean;
  readonly said: string;
}

/** Runs a compiler within its limits. */
async function runCompiler(command: string, args: readonly string[], cwd: string, env: Readonly<Record<string, string>> = {}): Promise<Ended> {
  const [shell, ...limited] = within(COMPILER_LIMITS);
  const child = spawn(shell, [...limited, command, ...args], { cwd, env: { ...process.env, ...env }, stdio: ['ignore', 'ignore', 'pipe'] });
  const said = text(child.stderr);
  const [status]: unknown[] = await once(child, 'close');
  return { isGood: status === 0, said: await said };
}

/** The crate of a program with this name. */
export function crateOf({ crates }: Builds, name: string): Crate {
  const crate = crates.find((one) => one.name === name);
  if (crate === undefined) throw new Error(`the program has no crate ${name}`);
  return crate;
}

/** The name of the crate that has `main`. */
export function mainOf({ crates }: Builds): string {
  const last = crates.at(-1);
  if (last === undefined) throw new Error('a program needs a crate');
  return last.name;
}

let ownRustc: string | undefined;

/** The path of the rustc that `rust-toolchain.toml` names. */
export function rustc(): string {
  // The folder that it runs in decides which one this is.
  ownRustc ??= join(runText('/bin/sh', ['-c', 'cd "$1" && rustc --print sysroot', 'sh', REPOSITORY]), 'bin/rustc');
  return ownRustc;
}

/** What rustc is given for each level. A panic ends the program there too, and both levels check the same. */
const RUST_OPTIONS: Readonly<Record<RustLevel, readonly string[]>> = { 'rustc-O0': ['-C', 'opt-level=0'], 'rustc-O3': ['-C', 'opt-level=3'] };
const RUST_CHECKS = ['-C', 'panic=abort', '-C', 'overflow-checks=on', '--error-format=json'];

/** The lint that stops a constant which takes too long to compute. Without it, one that loops without end is computed without end. */
const KEPT_LINT = 'long-running-const-eval';

let ownLints: string[] | undefined;

/** Allows all that rustc warns of or would only refuse as a lint. Whoever only knows warnings has no option for the second. */
function lintOptions(): string[] {
  ownLints ??= [...runText(rustc(), ['-W', 'help']).matchAll(/^ +([a-z][\w-]*) +deny /gm)].map(([, name = '']) => name).filter((name) => name !== KEPT_LINT);
  return ['-A', 'warnings', ...ownLints.flatMap((name) => ['-A', name])];
}

/** Compiles a crate with rustc, whose dependencies are in the folder `out` already. Gives what it refuses, or nothing. */
async function compileRust(builds: Builds, name: string, options: readonly string[], out: string): Promise<Refusals | undefined> {
  if (builds.settled.includes(name) && ['rlib', 'rmeta'].some((ending) => existsSync(join(out, `lib${name}.${ending}`)))) return undefined;
  const { rust, dependencies, edition, features, env, debugAssertions } = crateOf(builds, name);
  const own = [
    '--edition', String(edition), '-C', `debug-assertions=${debugAssertions ? 'on' : 'off'}`, ...features.flatMap((feature) => ['--cfg', `feature="${feature}"`]),
    ...dependencies.flatMap((below) => ['--extern', below]), '-L', out, '--out-dir', out, '--crate-name', name,
    ...(name === mainOf(builds) ? ['--crate-type', 'bin', '-C', `link-arg=${builds.end.object}`] : ['--crate-type', 'rlib']),
  ];
  const { isGood, said } = await runCompiler(rustc(), [...RUST_CHECKS, ...lintOptions(), ...options, ...own, rust], builds.folder, env);
  if (isGood) return undefined;
  const refusals = readRustc(said, rust);
  if (refusals.placed.length + refusals.others.length > 0) return refusals;
  // It says nothing when it is ended at a limit, as for a static of a gigabyte. Which case that is can still be found.
  return { placed: [], others: [`rustc ended without an error, as it does at its limits. ${said.trim()}`.trim()] };
}

/** Has rustc check a crate, and write what those that use it need for a check. */
export async function checkRust(builds: Builds, name: string): Promise<Refusals | undefined> {
  const out = join(builds.folder, 'checked');
  mkdirSync(out, { recursive: true });
  return await compileRust(builds, name, ['--emit=metadata'], out);
}

/** Builds a program with rustc, and gives its path, or what rustc refuses only now. */
export async function buildRust(builds: Builds, level: RustLevel): Promise<string | Refused> {
  const out = join(builds.folder, level);
  mkdirSync(out, { recursive: true });
  for (const { name } of builds.crates) {
    const refusals = await compileRust(builds, name, [...RUST_OPTIONS[level], '--emit=link'], out);
    if (refusals !== undefined) return { crate: name, refusals };
  }
  return join(out, mainOf(builds));
}

/** The crates that our compiler compiles too. */
function ownCrates({ crates }: Builds): Crate[] {
  return crates.filter(({ isForeign }) => !isForeign);
}

/** Writes the manifest for the crates of a program up to this one, and gives its path. */
export function writeManifest(builds: Builds, last: string, archives: readonly string[] = []): string {
  const { folder, end } = builds;
  const all = ownCrates(builds);
  const names = new Set(all.map(({ name }) => name));
  const crates = all.slice(0, all.findIndex(({ name }) => name === last) + 1).map(({ name, rattle, dependencies, library, edition, features, env, debugAssertions }) => ({
    name, root: rattle, dependencies: [...library, ...dependencies.filter((below) => names.has(below))], edition, features, env, debugAssertions, library: false,
  }));
  const link = { c: [relative(folder, end.source)], frameworks: [], archives: archives.map((path) => relative(folder, path)), bundle: null };
  const file = join(folder, `${last}.json`);
  writeFileSync(file, `${JSON.stringify({ format: 1, program: last, target: 'aarch64-macos', minimumSystem: '14.4', crates, link, axioms: [] }, null, 1)}\n`);
  return file;
}

/** Runs a step of the official compiler, such as `mir`, which writes what the interpreter takes. */
export async function runStep({ rattle }: Toolchain, step: string, args: readonly string[], cwd: string): Promise<void> {
  await runMeasured(rattle, [step, '--library-crates', LIBRARY_CRATES.join(','), ...args], { cwd });
}

/** The options for a crate that uses crates of the standard library. */
export function libraryOptions({ library }: Toolchain, names: readonly string[]): string[] {
  return names.flatMap((name) => ['--interface', join(library, `${name}.interface`), '--codegen-interface', join(library, `${name}.codegen-interface`)]);
}

/** Runs a step for each crate that our compiler compiles, and gives the files that it writes. `vrc` gives none of these. */
export async function runSteps(builds: Builds, step: 'mir' | 'shims'): Promise<string[]> {
  const { folder, toolchain } = builds;
  const crates = ownCrates(builds);
  const names = new Set(crates.map(({ name }) => name));
  const out = join(folder, 'steps');
  mkdirSync(out, { recursive: true });
  const file = (crate: string, ending: string): string => join(out, `${crate}.${ending}`);
  const files: string[] = [];
  for (const { name, rattle, dependencies, library, edition, features, env, debugAssertions } of crates) {
    const options = [
      // As `crate_options` in `vrc/src/compile.rs` has them.
      '--crate-name', name, '--cfg-target', 'aarch64-macos', '--edition', `${name}/${edition}`, ...features.flatMap((feature) => ['--feature', `${name}/${feature}`]),
      ...Object.entries(env).flatMap(([variable, value]) => ['--env', `${name}/${variable}=${value}`]), ...(debugAssertions ? [] : ['--no-debug-assertions', name]),
      ...libraryOptions(toolchain, library), ...dependencies.filter((below) => names.has(below)).flatMap((below) => ['--interface', file(below, 'rti'), '--codegen-interface', file(below, 'rtc')]),
    ];
    if (name !== mainOf(builds)) await runStep(toolchain, 'interface', [...options, '--output', file(name, 'rti'), '--codegen-output', file(name, 'rtc'), rattle], folder);
    const written = file(name, step === 'shims' ? 'rs' : step);
    await runStep(toolchain, step, [...options, '--output', written, rattle], folder);
    files.push(written);
  }
  return files;
}

/** Makes an archive of the crate that only rustc compiles, if there is one with code, and of the shims through which the others call it. */
async function buildForeign(builds: Builds): Promise<string[]> {
  const foreign = builds.crates.find(({ isForeign }) => isForeign);
  if (foreign === undefined || readFileSync(join(builds.folder, foreign.rust), 'utf8').trim() === '') return [];
  const shims = await runSteps(builds, 'shims');
  const [out, options] = [join(builds.folder, 'steps'), RUST_OPTIONS['rustc-O3']];
  for (const name of [...foreign.dependencies, foreign.name]) {
    const refusals = await compileRust(builds, name, [...options, '--emit=link'], out);
    if (refusals !== undefined) throw new Error(`rustc refuses the crate ${name}, which it has checked: ${refusals.placed[0]?.message}`);
  }
  const root = join(out, 'shims.rs');
  // Only a crate that is named is linked.
  writeFileSync(root, [`extern crate ${foreign.name};`, ...shims.map((path, index) => `#[path = ${JSON.stringify(basename(path))}] mod shims_${index};`)].join('\n'));
  const { isGood, said } = await runCompiler(rustc(), ['--edition', '2024', ...RUST_CHECKS, ...lintOptions(), ...options, '--crate-type', 'staticlib', '--extern', foreign.name, '-L', out, '--out-dir', out, root], builds.folder);
  if (!isGood) throw new Error(`rustc refuses the shims that our compiler has written: ${said.trim()}`);
  return [join(out, 'libshims.a')];
}

/** Has our compiler check a crate and those below it, which it must have accepted before. */
export async function checkRattle(builds: Builds, name: string): Promise<Refusals | undefined> {
  const { isGood, said } = await runCompiler(builds.vrc, ['check', '--manifest', writeManifest(builds, name), '--store', builds.store], builds.folder);
  if (isGood) return undefined;
  const refusals = readRattle(said, crateOf(builds, name).rattle);
  if (refusals.placed.length + refusals.others.length === 0) throw new Error(`our compiler failed on ${name} and gave no error: ${said.trim()}`);
  return refusals;
}

/** Builds a program with our compiler, and gives its path. Throws if it can't, since it has checked the program before. */
export async function buildRattle(builds: Builds, level: RattleLevel): Promise<string> {
  const name = mainOf(builds);
  const out = join(builds.folder, level, name);
  mkdirSync(join(builds.folder, level), { recursive: true });
  await buildProgram({ manifest: writeManifest(builds, name, await buildForeign(builds)), level, out, store: builds.store, limits: COMPILER_LIMITS }, builds.vrc);
  return out;
}
