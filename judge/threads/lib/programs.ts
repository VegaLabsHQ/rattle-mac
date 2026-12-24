/* Builds the programs of this folder: with our compiler, with one that takes the order from all atomic operations, and with rustc. */
import { execFile } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, symlinkSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { promisify } from 'node:util';
import { run, runText } from '../../../chain/lib/run.ts';
import { DEVELOPMENT_TOOLCHAIN, developmentVrc } from '../../../chain/toolchain.ts';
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
  const target = join(REPOSITORY, 'target/weak-atomics');
  run('cargo', ['build', '--quiet', '--release', '--locked', '--package', 'vrc', '--features', 'weak-atomics', '--manifest-path', join(REPOSITORY, 'Cargo.toml'), '--target-dir', target]);
  mkdirSync(join(WEAK, 'bin'), { recursive: true });
  for (const part of ['runtime', 'library', 'harness', 'bin/rattle']) if (!existsSync(join(WEAK, part))) symlinkSync(join(DEVELOPMENT_TOOLCHAIN, part), join(WEAK, part));
  const [built, vrc] = [join(target, 'release/vrc'), join(WEAK, 'bin/vrc')];
  if (!existsSync(vrc) || !readFileSync(vrc).equals(readFileSync(built))) {
    const partial = `${vrc}.partial-${process.pid}`;
    copyFileSync(built, partial);
    renameSync(partial, vrc);
  }
  if (!runText(vrc, ['--version']).includes('weak-atomics')) throw new Error(`${vrc} orders atomic operations`);
  return vrc;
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
