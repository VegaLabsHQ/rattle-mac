/* Builds what the judge of programs in MIR runs, all from this worktree. */
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { type CrateSources, crateSources, officialCrates } from '../../../chain/crates.ts';
import { compileModules, compileRuntimeNow, type Level, linkProgram } from '../../../chain/lib/clang.ts';
import { applyPatch, cloneFolder } from '../../../chain/lib/folder.ts';
import { runMeasured } from '../../../chain/lib/measure.ts';
import { run } from '../../../chain/lib/run.ts';
import { sha256 } from '../../../chain/lib/sha256.ts';
import { ensureTranslator, translateModules } from '../../../chain/lib/translator.ts';
import { buildOfficial } from '../../../chain/native.ts';
import { packFolder } from '../../../chain/pack.ts';
import { LIBRARY_CRATES } from '../../../chain/toolchain.ts';
import { isInput, repositoryFiles } from '../../lib/items.ts';
import { REPOSITORY } from '../../lib/steps.ts';

/** The paths of the programs that the judge uses, and of the objects that every program gets. */
export interface Tools {
  readonly translate: string;
  /** The official generator, which writes a program for a seed and what the official interpreter makes of it */
  readonly fuzz: string;
  /** The official interpreter for any program: `judge/mir/interpret` */
  readonly interpret: string;
  /** The runtime, but for the object that has `main` */
  readonly runtime: readonly string[];
}

/** A crate to compile. */
export interface Crate {
  readonly name: string;
  /** The path of its root module from the folder where the compiler runs */
  readonly root: string;
  /** The crates that it uses, each after those that it depends on itself */
  readonly dependencies: readonly string[];
}

const WORK = join(REPOSITORY, 'build/mir');

/** Where the tools go. Beside the programs there is what compiling another program with the official crates needs. */
const TOOLS = join(WORK, 'tools');
const PATCH = join(REPOSITORY, 'judge/mir/official.patch');

/** A file that says that the tools stay as they are, though the translator or the runtime is no longer what they were built with. It has
 * the hash of the runtime whose objects are there. */
const KEPT = join(TOOLS, 'kept');

/** What the compiler here, the generator and the runtime depend on. */
const INPUTS = ['Cargo.lock', 'rust-toolchain.toml', 'antt-link/', 'chain/', 'judge/mir/lib/tools.ts', 'judge/mir/official.patch', 'pins/', 'runtime/', 'translate/src/', 'vrc/config/'];

/** The folders of the two official crates that the patch changes. */
const CHANGED = ['compiler/backend/codegen/baseline/tests/fuzz', 'compiler/backend/codegen/baseline/tests/programs'];
const GENERATOR = 'compiler/backend/codegen/baseline/tests/fuzz:x64_fuzz';

/** The crates that aren't in the reference pack, so that they are compiled here. */
const OWN = ['test_programs', 'x64_fuzz'];

/** The program that runs any program. Its crate is ours, and uses the official ones. */
const INTERPRETER: Crate = { name: 'interpret', root: 'judge/mir/interpret/src/main.rt', dependencies: ['core', 'base', 'encoding', 'interpreter', 'mir', 'test_programs', 'std'] };

/** Makes a folder with all that another has, as links but for the folders at some paths, which are copies. */
export function overlay(from: string, to: string, copied: readonly string[]): void {
  mkdirSync(to);
  for (const entry of readdirSync(from)) {
    const [source, target] = [join(from, entry), join(to, entry)];
    const inside = copied.filter((path) => path.startsWith(`${entry}/`)).map((path) => path.slice(entry.length + 1));
    if (copied.includes(entry)) cloneFolder(source, target);
    else if (inside.length > 0) overlay(source, target, inside);
    else symlinkSync(source, target);
  }
}

/** Gives the official sources with the patch. */
function patchedSources(folder: string): CrateSources {
  const { rattle, generated } = crateSources();
  overlay(rattle, join(folder, 'rattle'), CHANGED);
  applyPatch(folder, PATCH);
  return { rattle: join(folder, 'rattle'), generated };
}

/** The hash of some files and folders of the repository. */
function hashOf(inputs: readonly string[]): string {
  const files = repositoryFiles(REPOSITORY).filter((file) => isInput(inputs, file)).toSorted();
  return sha256(files.map((file) => `${file} ${sha256(readFileSync(join(REPOSITORY, file)))}\n`).join(''));
}

/** The hash of all that the result for a seed depends on. */
export function resultKey(ways: readonly string[]): string {
  return sha256(`${ways.join(',')} ${hashOf([...INPUTS, 'judge/lib/', 'judge/mir/'])}`);
}

/** Where the compiler wrote what it made of an official crate. Those of `OWN` are with the tools, and the others in the pack. */
function officialFile(crate: string, kind: string): string {
  return join(OWN.includes(crate) ? join(TOOLS, 'crates') : join(packFolder(), 'stage5'), `${crate}.${kind}`);
}

/** Compiles a crate into a folder, with the compiler of the tools. It runs in the folder `cwd`. Another function may say where the
 * files of the crates below it are. */
export async function compileCrate({ name, root, dependencies }: Crate, cwd: string, folder: string, fileOf: (crate: string, kind: string) => string = officialFile): Promise<void> {
  const below = dependencies.flatMap((crate) => ['--interface', fileOf(crate, 'interface'), '--codegen-interface', fileOf(crate, 'codegen-interface')]);
  for (const kind of ['interface', 'codegen-interface', 'bodies']) {
    await runMeasured(join(TOOLS, 'rattle'), [kind, '--library-crates', LIBRARY_CRATES.join(','), '--crate-name', name, '--output', join(folder, `${name}.${kind}`), ...below, root], { cwd });
  }
}

/** Makes an executable of what the compiler wrote for the crates of a program. */
export async function linkCrates(name: string, bodies: readonly string[], work: string, out: string, level: Level = 'O2'): Promise<void> {
  const [modules, objects] = [join(work, `${name}-modules`), join(work, `${name}-objects`)];
  await translateModules(ensureTranslator(), name, modules, bodies);
  const compiled = await compileModules(modules, level, objects);
  const runtime = readdirSync(join(TOOLS, 'runtime')).map((file) => join(TOOLS, 'runtime', file));
  await linkProgram({ name, inputs: [...compiled.objects, ...runtime], level, out });
}

/** Does something with a new folder for files that nobody needs afterwards. */
async function withWork<Result>(name: string, action: (work: string) => Promise<Result>): Promise<Result> {
  const work = join(WORK, `${name}-work-${process.pid}`);
  mkdirSync(work, { recursive: true });
  try {
    return await action(work);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** Compiles a program of ours that uses the official crates, unless it is there already, and gives its path. The tools must be there. */
export async function ensureProgram(crate: Crate): Promise<string> {
  const [out, folder] = [join(TOOLS, crate.name), dirname(crate.root)];
  const key = sha256(`${readFileSync(join(TOOLS, 'key'), 'utf8')} ${hashOf([`${folder}/`])}`);
  if (existsSync(`${out}.key`) && readFileSync(`${out}.key`, 'utf8') === key) return out;
  await withWork(crate.name, async (work) => {
    await compileCrate(crate, REPOSITORY, work);
    const official = officialCrates(crateSources(), GENERATOR).map(({ name }) => officialFile(name, 'bodies')).slice(0, -1);
    await linkCrates(crate.name, [...official, join(work, `${crate.name}.bodies`)], work, out);
  });
  writeFileSync(`${out}.key`, key);
  return out;
}

let shrink: string | undefined;

/** Builds the program that makes smaller programs of one, once in this process, and gives its path. */
export function ensureShrink(): string {
  const target = join(REPOSITORY, 'target');
  if (shrink === undefined) run('cargo', ['build', '--quiet', '--release', '--locked', '--package', 'translate', '--example', 'shrink', '--manifest-path', join(REPOSITORY, 'Cargo.toml'), '--target-dir', target]);
  shrink = join(target, 'release/examples/shrink');
  return shrink;
}

/** Builds the compiler that runs here, and with it the official generator. */
async function buildTools(): Promise<void> {
  const { rattle, runtime } = await buildOfficial();
  copyFileSync(rattle, join(TOOLS, 'rattle'));
  for (const object of runtime) copyFileSync(object, join(TOOLS, 'runtime', basename(object)));
  await withWork('tools', async (work) => {
    const sources = patchedSources(work);
    const crates = officialCrates(sources, GENERATOR);
    for (const crate of crates.filter(({ name }) => OWN.includes(name))) await compileCrate(crate, sources.rattle, join(TOOLS, 'crates'));
    await linkCrates('x64_fuzz', crates.map(({ name }) => officialFile(name, 'bodies')), work, join(TOOLS, 'x64_fuzz'));
  });
}

/** Keeps the tools that are there now, whatever changes afterwards. What is judged is still translated by the translator of this worktree
 * and gets its runtime. This is for `judge/faults`, which plants a fault there and must not have it in what judges. */
export async function keepTools(): Promise<void> {
  await ensureTools();
  writeFileSync(KEPT, hashOf(['runtime/']));
}

/** What has to be made anew: all tools, only the runtime that programs get, or nothing. `kept` and `made` are the hashes that are written down
 * beside the tools, and the others are those of now. */
export function whatIsOld(kept: string | undefined, made: string | undefined, runtime: string, all: string): 'all' | 'runtime' | 'nothing' {
  if (kept !== undefined) return kept === runtime ? 'nothing' : 'runtime';
  return made === all ? 'nothing' : 'all';
}

function readIfThere(file: string): string | undefined {
  return existsSync(file) ? readFileSync(file, 'utf8') : undefined;
}

/** Gives all tools, and builds those that aren't there or that are made of something else than what is here now. */
export async function ensureTools(): Promise<Tools> {
  const [done, key] = [join(TOOLS, 'key'), hashOf(INPUTS)];
  const own = hashOf(['runtime/']);
  const old = whatIsOld(readIfThere(KEPT), readIfThere(done), own, key);
  if (old === 'runtime') {
    compileRuntimeNow(join(TOOLS, 'runtime'));
    writeFileSync(KEPT, own);
  } else if (old === 'all') {
    rmSync(TOOLS, { recursive: true, force: true });
    for (const folder of ['crates', 'runtime']) mkdirSync(join(TOOLS, folder), { recursive: true });
    await buildTools();
    writeFileSync(done, key);
  }
  const runtime = readdirSync(join(TOOLS, 'runtime')).filter((file) => file !== 'start.o').map((file) => join(TOOLS, 'runtime', file));
  return { translate: ensureTranslator(), fuzz: join(TOOLS, 'x64_fuzz'), interpret: await ensureProgram(INTERPRETER), runtime };
}
