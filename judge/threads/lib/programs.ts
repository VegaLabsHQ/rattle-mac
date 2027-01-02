/* Builds the programs of this folder: with our compiler, with one that takes the order from all atomic operations, and with rustc. */
import { execFile, spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { promisify } from 'node:util';
import { buildRust } from '../../../chain/lib/cargo.ts';
import { runText } from '../../../chain/lib/run.ts';
import { DEVELOPMENT_TOOLCHAIN, developmentVrc, MANIFEST, MANIFEST_FORMAT, toolchainIn } from '../../../chain/toolchain.ts';
import { readPins } from '../../../pins/pins.ts';
import { buildProgram, type LEVELS } from '../../lib/build.ts';
import { REPOSITORY } from '../../lib/steps.ts';

/** The folder of this judge's programs. */
export const FOLDER: string = join(REPOSITORY, 'judge/threads');

/** Where it puts what it makes. */
export const WORK: string = join(REPOSITORY, 'build/threads');

/** The toolchain whose `vrc` translates every atomic operation as one that orders nothing. */
const WEAK = join(WORK, 'weak');

/** What to build of a source file in `src/`. */
export interface Request {
  /** The name of the file, without its ending */
  readonly name: string;
  readonly features?: readonly string[];
  /** The C files in `parts/` that it calls */
  readonly parts?: readonly string[];
  readonly level?: (typeof LEVELS)[number];
  /** Whether no atomic operation is to order anything */
  readonly isWeak?: boolean;
}

/** Gives the path of a `vrc` with the feature `weak-atomics`, in a toolchain that has all else from the one of this worktree. */
export function weakVrc(): string {
  // This brings the rest of the toolchain up to date.
  developmentVrc();
  const built = buildRust({ file: 'vrc', options: ['--package', 'vrc', '--features', 'weak-atomics'], target: join(REPOSITORY, 'target/weak-atomics') });
  mkdirSync(join(WEAK, 'bin'), { recursive: true });
  for (const part of ['runtime', 'library', 'harness', 'bin/rattle', MANIFEST]) if (!existsSync(join(WEAK, part))) symlinkSync(join(DEVELOPMENT_TOOLCHAIN, part), join(WEAK, part));
  const vrc = join(WEAK, 'bin/vrc');
  if (!existsSync(vrc) || !readFileSync(vrc).equals(readFileSync(built))) {
    const partial = `${vrc}.partial-${process.pid}`;
    copyFileSync(built, partial);
    renameSync(partial, vrc);
  }
  if (!runText(vrc, ['--version']).includes('weak-atomics')) throw new Error(`${vrc} orders atomic operations`);
  return vrc;
}

/** Throws unless this `vrc` refuses to work in a release, whose programs would have no order then. */
export function checkWeakIsRefused(vrc: string): void {
  const folder = join(WORK, 'weak-release');
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(join(folder, 'bin'), { recursive: true });
  // It finds its toolchain by where it is, so this is no link.
  copyFileSync(vrc, join(folder, 'bin/vrc'));
  symlinkSync(toolchainIn(DEVELOPMENT_TOOLCHAIN).rattle, join(folder, 'bin/rattle'));
  // It refuses before it reads anything else of a release.
  writeFileSync(join(folder, MANIFEST), JSON.stringify({ format: MANIFEST_FORMAT }));
  const { status, stderr } = spawnSync(join(folder, 'bin/vrc'), ['check', '--manifest', join(folder, 'vrc.json')], { encoding: 'utf8' });
  if (status !== 1 || !stderr.includes('built with weak-atomics, which only tests may use, and this is a release')) throw new Error(`a vrc without order works in a release: status ${status}, ${stderr}`);
}

/** Runs a program while others run too, and gives its standard output. Throws if it fails. */
export async function capture(command: string, args: readonly string[]): Promise<string> {
  const { stdout } = await promisify(execFile)(command, [...args], { maxBuffer: 1 << 28 });
  return stdout;
}

/** Builds a program with our compiler and gives its path. */
export async function build({ name, features = [], parts = [], level = 'O3', isWeak = false }: Request): Promise<string> {
  const variant = [name, ...features, ...(isWeak ? ['weak'] : []), level].join('-');
  mkdirSync(WORK, { recursive: true });
  const [manifest, out] = [join(WORK, `${variant}.json`), join(WORK, variant)];
  const from = relative(WORK, FOLDER);
  const crate = { name, root: `${from}/src/${name}.rs`, dependencies: ['core', 'std'], edition: 2024, features, env: {}, debugAssertions: false, library: false };
  const link = { c: parts.map((part) => `${from}/parts/${part}`), frameworks: [], archives: [], bundle: null };
  writeFileSync(manifest, JSON.stringify({ format: 1, program: name, target: 'aarch64-macos', minimumSystem: readPins().tools.minimumMacos, crates: [crate], link, axioms: [] }));
  await (isWeak ? buildProgram({ manifest, level, out }, weakVrc()) : buildProgram({ manifest, level, out }));
  return out;
}
