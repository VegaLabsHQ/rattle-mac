/* Builds the programs of this repository that are written in Rust. */
import { mkdirSync } from 'node:fs';
import { basename, join } from 'node:path';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { run } from './run.ts';

const REPOSITORY = join(import.meta.dirname, '../..');

/** The packages that have a program of the same name. */
export type RustProgram = 'translate' | 'vrc';

/** What to build with `cargo`. */
export interface RustBuild {
  /** The program, as a path in the folder `release` */
  readonly file: string;
  /** What tells `cargo build` to build it */
  readonly options: readonly string[];
  /** The folder that has the workspace. Without one it is this worktree */
  readonly repository?: string;
  /** Where `cargo` keeps what it has built. Without one it is `target` in the workspace */
  readonly target?: string;
}

/** The variables that make a program the same in whichever folder and with whichever Xcode it is built: `vrc` is released as it was judged,
 * and nobody's folders belong in it. */
function buildVariables(repository: string): NodeJS.ProcessEnv {
  const { clang, sdk } = appleTools();
  return {
    ...process.env,
    // Cargo splits `RUSTFLAGS` at spaces, which the path of a folder may have. It doesn't read that one if this one is there.
    CARGO_ENCODED_RUSTFLAGS: `--remap-path-prefix=${repository}=.`,
    MACOSX_DEPLOYMENT_TARGET: readPins().tools.minimumMacos,
    SDKROOT: sdk,
    CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER: clang,
  };
}

/** Runs a command that builds a program, and then puts a copy into its place unless the same is there already. */
const BUILD = 'new=$1; place=$2; shift 2; "$@" || exit; cmp -s "$new" "$place" || { cp -c "$new" "$place.partial" && mv "$place.partial" "$place"; }';

/** Builds a program and gives its path. Many processes may do this at once, while others start the program. On macOS each `cargo build` deletes
 * the program and copies it again, also if nothing has changed. Whoever starts it at that moment finds no file, or macOS finds none when it
 * checks the new program, and kills it. So all start a copy that only a changed program replaces. */
export function buildRust({ file, options, repository = REPOSITORY, target = join(repository, 'target') }: RustBuild): string {
  const programs = join(target, 'programs');
  const program = join(programs, basename(file));
  mkdirSync(programs, { recursive: true });
  const cargo = ['cargo', 'build', '--quiet', '--release', '--locked', ...options, '--manifest-path', join(repository, 'Cargo.toml'), '--target-dir', target];
  // The next one must not delete the program while this one copies it. The system frees `lockf` however its process ends.
  run('/usr/bin/lockf', ['-k', join(programs, 'lock'), '/bin/sh', '-c', BUILD, 'sh', join(target, 'release', file), program, ...cargo], { env: buildVariables(repository) });
  return program;
}

const built = new Map<RustProgram, string>();

/** Builds a program from this worktree, once in this process, and gives its path. */
export function ensureProgram(name: RustProgram): string {
  const program = built.get(name) ?? buildRust({ file: name, options: ['--package', name] });
  built.set(name, program);
  return program;
}
