/* Builds the programs of this repository that are written in Rust. */
import { join } from 'node:path';
import { run } from './run.ts';

const REPOSITORY = join(import.meta.dirname, '../..');

/** The packages that have a program of the same name. */
export type RustProgram = 'translate' | 'vrc';

const built = new Set<RustProgram>();

/** Builds a program from this worktree, once in this process, and gives its path. */
export function ensureProgram(name: RustProgram): string {
  const target = join(REPOSITORY, 'target');
  if (!built.has(name)) run('cargo', ['build', '--quiet', '--release', '--locked', '--package', name, '--manifest-path', join(REPOSITORY, 'Cargo.toml'), '--target-dir', target]);
  built.add(name);
  return join(target, 'release', name);
}
