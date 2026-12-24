/* Builds the official tests from the official source with our two patches, so that each writes the MIR of its programs. */
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { type CrateSources, crateSources, type OfficialCrate, officialCrates } from '../../../chain/crates.ts';
import { applyPatch } from '../../../chain/lib/folder.ts';
import { packFolder } from '../../../chain/pack.ts';
import { LIBRARY_CRATES } from '../../../chain/toolchain.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { compileCrate, type Crate, linkCrates, overlay } from '../../mir/lib/tools.ts';
import type { OfficialTest } from './tests.ts';

/** The patches, in the order in which they are applied. */
export const PATCHES: readonly string[] = [join(import.meta.dirname, '../../mir/official.patch'), join(import.meta.dirname, '../units.patch')];

/** What the paths in a patch start with. */
const TOP = 'rattle/';

/** The part of a patch that changes something. Before that it says what it is for. */
export function changesOf(patch: string): string {
  const start = patch.search(/^diff --git /m);
  if (start === -1) throw new Error('the patch changes nothing');
  return patch.slice(start);
}

/** Lists the files that a patch changes or adds, from the official `rattle/`. */
export function filesOf(patch: string): string[] {
  return [...patch.matchAll(/^\+\+\+ b\/(.+)$/gm)].map(([, path = '']) => {
    if (!path.startsWith(TOP)) throw new Error(`the patch changes ${path}, which isn't below ${TOP}`);
    return path.slice(TOP.length);
  });
}

/** The folders of some files, but for those that are in another one of them. */
export function foldersOf(files: readonly string[]): string[] {
  const folders = [...new Set(files.map((file) => dirname(file)))];
  return folders.filter((folder) => !folders.some((other) => folder.startsWith(`${other}/`))).toSorted();
}

/** The folder of a label, which leaves out the target after the colon. */
function folderOf(label: string): string {
  return label.replace(/:[^:]*$/, '');
}

/** Puts crates of several programs into one list, in which each comes after those that it depends on. */
export function merge(programs: readonly (readonly OfficialCrate[])[]): OfficialCrate[] {
  return [...new Map(programs.flat().map((crate) => [crate.label, crate])).values()];
}

/** The crates that have to be compiled here: those that the reference pack lacks, those that a patch changes, and all above them.
 * They are given each after those that it depends on. */
export function ownCrates(crates: readonly OfficialCrate[], isPacked: (name: string) => boolean, changed: readonly string[]): OfficialCrate[] {
  const own = new Set<string>();
  return crates.filter(({ label, name, dependencies }) => {
    const folder = folderOf(label);
    const isChanged = changed.some((file) => file === `${folder}/BUILD.bazel` || file.startsWith(`${folder}/src/`));
    if (!isPacked(name) || isChanged || dependencies.some((it) => own.has(it))) own.add(name);
    return own.has(name);
  });
}

/** The line that starts a program. Every official test has it once at the start of a line. */
const MAIN = '\nfn main() {\n';

/** What the `main` of a test is called instead, since no crate can call the `main` of another one. */
const CALLED = 'run_official_test';

/** Lets another crate call the `main` of a test. */
export function withPublicMain(source: string): string {
  const parts = source.split(MAIN);
  if (parts.length !== 2) throw new Error(`a test has ${parts.length - 1} lines ${MAIN.trim()}, and not one`);
  return parts.join(MAIN.replace('fn main', `pub fn ${CALLED}`));
}

/** The source of a program that is the test which the last part of its own path names. All tests share most of their code, so this is much faster to
 * build than a program for each. */
export function programOf(names: readonly string[]): string {
  const arms = names.map((name) => `        Some("${name}") => ${name}::${CALLED}(),\n`).join('');
  return `fn main() {\n    let path = std::env::args().next().unwrap_or_default();\n    match path.rsplit('/').next() {\n${arms}        _ => panic!("no test has this name"),\n    }\n}\n`;
}

/** Gives the official sources with the patches and with tests that can be called, in a new folder. */
function patchedSources(folder: string, changed: readonly string[], tests: readonly string[]): CrateSources {
  const { rattle, generated } = crateSources();
  const mains = tests.map((label) => `${folderOf(label)}/src/main.rt`);
  overlay(rattle, join(folder, 'rattle'), foldersOf([...changed, ...mains]));
  for (const patch of PATCHES) applyPatch(folder, patch);
  for (const main of mains) {
    const file = join(folder, 'rattle', main);
    writeFileSync(file, withPublicMain(readFileSync(file, 'utf8')));
  }
  return { rattle: join(folder, 'rattle'), generated };
}

/** The name of the program. */
const PROGRAM = 'writers';

/** The program of ours that is compiled with the tests, and the folder that its path starts from. */
const OWN: Crate = { name: 'alignment', root: 'judge/vectors/alignment.rs', dependencies: ['core', ...LIBRARY_CRATES.filter((name) => name !== 'core')] };

/** What was built. */
export interface Writers {
  /** The program with all tests */
  readonly program: string;
  /** The MIR of `alignment.rs`, as the compiler writes that of a crate */
  readonly alignment: string;
}

/** Builds a program with all these tests in a folder, which it empties first. The tools of `judge/mir` have to be there. */
export async function buildWriters(tests: readonly OfficialTest[], folder: string): Promise<Writers> {
  rmSync(folder, { recursive: true, force: true });
  const own = join(folder, 'crates');
  mkdirSync(own, { recursive: true });
  const changed = PATCHES.flatMap((patch) => filesOf(readFileSync(patch, 'utf8')));
  const labels = tests.map(({ label }) => label);
  const sources = patchedSources(folder, changed, labels);
  const crates = merge(labels.map((label) => officialCrates(sources, label)));
  const stage = join(packFolder(), 'stage5');
  const packed = new Set(readdirSync(stage));
  const mine = ownCrates(crates, (name) => packed.has(`${name}.bodies`), [...changed, ...labels.map((label) => `${folderOf(label)}/src/main.rt`)]);
  const names = new Set(mine.map(({ name }) => name));
  const fileOf = (crate: string, kind: string): string => join(names.has(crate) ? own : stage, `${crate}.${kind}`);
  await compileCrate(OWN, REPOSITORY, own, fileOf);
  for (const crate of mine) await compileCrate(crate, sources.rattle, own, fileOf);
  const mains = crates.filter(({ label }) => labels.includes(label)).map(({ name }) => name);
  writeFileSync(join(folder, 'main.rt'), programOf(mains));
  await compileCrate({ name: PROGRAM, root: 'main.rt', dependencies: ['core', 'std', ...mains] }, folder, own, fileOf);
  names.add(PROGRAM);
  const out = join(folder, PROGRAM);
  await linkCrates(PROGRAM, [...crates.map(({ name }) => name), PROGRAM].map((name) => fileOf(name, 'bodies')), folder, out, 'O1');
  return { program: out, alignment: join(own, `${OWN.name}.bodies`) };
}
