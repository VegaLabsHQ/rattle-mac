/* The folder that has all that programs are built with: `bin/rattle` and `bin/vrc`, the objects of the runtime, the compiled
 * standard library and the official harness of tests. Work on the compiler uses `build/toolchain/`, and a release has a folder of
 * its own, which `release.ts` makes. `manifest.json` in it says which of the two it is. */
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { readPins } from '../pins/pins.ts';
import { officialFolder } from './fetch.ts';
import { ensureProgram } from './lib/cargo.ts';
import { compileRuntimeNow } from './lib/clang.ts';
import { writerOf } from './lib/compiler-line.ts';
import { run } from './lib/run.ts';

/** The crates of the standard library, each after those that it depends on. */
export const LIBRARY_CRATES = ['core', 'os', 'access', 'heap', 'global', 'alloc', 'std'] as const;

/** What a program needs of a library crate: what others are checked against, its layouts and its MIR. */
const LIBRARY_KINDS = ['interface', 'codegen-interface', 'bodies'] as const;

/** The paths in a toolchain. */
export interface Toolchain {
  readonly rattle: string;
  /** The command that builds programs. It finds the rest by where it is itself */
  readonly vrc: string;
  /** The folder of the runtime's objects */
  readonly runtime: string;
  /** The folder of the library's files, which are named by crate and kind */
  readonly library: string;
  /** The folder of the official harness, which calls the tests of a crate */
  readonly harness: string;
}

/** What a toolchain is made of. */
export interface ToolchainParts {
  /** The native compiler */
  readonly rattle: string;
  readonly vrc: string;
  /** The objects of the runtime */
  readonly runtime: readonly string[];
  /** A folder with the files that this compiler, or an equal one, wrote for the library's crates */
  readonly library: string;
}

/** Where the toolchain is that this worktree has built last. */
export const DEVELOPMENT_TOOLCHAIN: string = join(import.meta.dirname, '../build/toolchain');

/** The file that says what a toolchain is. Without it `vrc` refuses to work. */
export const MANIFEST = 'manifest.json';

/** The version of its format, which `vrc/src/pins.rs` reads. */
export const MANIFEST_FORMAT = 1;

/** What it says of a toolchain that somebody works on. Its files change all the time, so it lists none of them. */
const DEVELOPMENT = `${JSON.stringify({ format: MANIFEST_FORMAT, development: true })}\n`;

/** The paths in the toolchain of a folder. */
export function toolchainIn(folder: string): Toolchain {
  return { rattle: join(folder, 'bin/rattle'), vrc: join(folder, 'bin/vrc'), runtime: join(folder, 'runtime'), library: join(folder, 'library'), harness: join(folder, 'harness') };
}

/** Gives the paths of this worktree's toolchain. Throws if there is none, or if its compiler isn't the one with the pinned patches. */
export function developmentToolchain(folder: string = DEVELOPMENT_TOOLCHAIN): Toolchain {
  const toolchain = toolchainIn(folder);
  // The compiler reads only files that it wrote itself, or that one of the same source did.
  const file = join(toolchain.library, `${LIBRARY_CRATES[0]}.interface`);
  if (!existsSync(file)) throw new Error(`${folder} is missing. Run: node chain/patched.ts`);
  const [own, pinned] = [writerOf(readFileSync(file)), readPins().patched.sourceHash];
  if (own !== pinned) throw new Error(`${folder} has the compiler of the source ${own}, and not of ${pinned}, which pins.json has. Run: node chain/patched.ts`);
  return toolchain;
}

/** Builds the `vrc` and the runtime of this worktree, puts them into its toolchain unless they are there already, and gives the path of
 * `vrc` there. */
export function developmentVrc(): string {
  const { vrc } = developmentToolchain();
  developmentRuntime();
  noteDevelopment();
  replaceIfOther(ensureProgram('vrc'), vrc);
  return vrc;
}

/** Gives a toolchain its manifest that was built before there were any. A `vrc` may read it at any moment. */
function noteDevelopment(): void {
  const manifest = join(DEVELOPMENT_TOOLCHAIN, MANIFEST);
  if (existsSync(manifest)) return;
  const partial = `${manifest}.partial-${process.pid}`;
  writeFileSync(partial, DEVELOPMENT);
  renameSync(partial, manifest);
}

let hasOwnRuntime = false;

/** Compiles the runtime of this worktree, puts its objects into its toolchain unless they are there already, and gives their paths. An
 * edit of the runtime needs no new compiler. This process does it once. */
export function developmentRuntime(): string[] {
  const toolchain = developmentToolchain();
  if (!hasOwnRuntime) {
    const work = mkdtempSync(join(tmpdir(), 'vega-runtime-'));
    try {
      const objects = compileRuntimeNow(work);
      for (const object of objects) replaceIfOther(object, join(toolchain.runtime, basename(object)));
      const names = new Set(objects.map((object) => basename(object)));
      for (const old of runtimeObjects(toolchain).filter((path) => !names.has(basename(path)))) rmSync(old);
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
    hasOwnRuntime = true;
  }
  return runtimeObjects(toolchain);
}

/** Puts a file in the place of another one, unless that has the same bytes. Other builds may use it now. */
function replaceIfOther(from: string, to: string): void {
  if (existsSync(to) && readFileSync(to).equals(readFileSync(from))) return;
  const partial = `${to}.partial-${process.pid}`;
  copyFileSync(from, partial);
  renameSync(partial, to);
}

/** The objects of a toolchain's runtime. */
export function runtimeObjects({ runtime }: Toolchain): string[] {
  return readdirSync(runtime).filter((file) => file.endsWith('.o')).toSorted().map((file) => join(runtime, file));
}

/** Makes the toolchain of a folder for somebody who works on the compiler, in place of the one that was there. */
export function writeToolchain(folder: string, parts: ToolchainParts): Toolchain {
  const partial = `${folder}.partial-${process.pid}`;
  const { rattle, vrc, runtime, library, harness } = toolchainIn(partial);
  try {
    for (const each of [join(partial, 'bin'), runtime, library, harness]) mkdirSync(each, { recursive: true });
    copyFileSync(parts.rattle, rattle);
    copyFileSync(parts.vrc, vrc);
    for (const object of parts.runtime) copyFileSync(object, join(runtime, basename(object)));
    for (const crate of LIBRARY_CRATES) for (const kind of LIBRARY_KINDS) copyFileSync(join(parts.library, `${crate}.${kind}`), join(library, `${crate}.${kind}`));
    const official = join(officialFolder(), 'rattle/bazel/harness');
    for (const entry of readdirSync(official).filter((name) => name !== 'BUILD.bazel')) cpSync(join(official, entry), join(harness, entry), { recursive: true });
    writeFileSync(join(partial, MANIFEST), DEVELOPMENT);
    run('chmod', ['-R', 'u+w', partial]);
    rmSync(folder, { recursive: true, force: true });
    renameSync(partial, folder);
  } finally {
    rmSync(partial, { recursive: true, force: true });
  }
  return toolchainIn(folder);
}
