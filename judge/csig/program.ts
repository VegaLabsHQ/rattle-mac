/* Builds programs of Rattle and C code, and runs them. The C code needs options of its own, and has functions with any number of
 * arguments. A `vrc.json` has no place for either, so this uses the parts that build the compiler itself. */
import { mkdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { compileC, compileModules, linkProgram } from '../../chain/lib/clang.ts';
import { type Limits, runMeasured } from '../../chain/lib/measure.ts';
import { compileToMir } from '../../chain/lib/mir.ts';
import { ensureTranslator, systemVariadics, translateModules, type Variadics } from '../../chain/lib/translator.ts';
import { developmentRuntime, developmentToolchain, LIBRARY_CRATES } from '../../chain/toolchain.ts';
import { LEVELS } from '../lib/build.ts';

/** A program. */
export interface ForeignProgram {
  readonly name: string;
  /** The folder that it is compiled in, and the path of its root module from there */
  readonly folder: string;
  readonly root: string;
  /** The paths of its C files */
  readonly c: readonly string[];
  /** More options for those */
  readonly cOptions?: readonly string[];
  /** The libraries of macOS that it is linked with */
  readonly libraries?: readonly string[];
  /** Its own functions of C that take any number of arguments, besides those of macOS */
  readonly variadics?: Variadics;
  /** Whether it writes to its standard error though all is right, which is then dropped */
  readonly isQuiet?: boolean;
}

/** The most that one run of a program may take. With a wrong call it may do anything. */
const LIMITS: Limits = { seconds: 60, bytes: 2 ** 28 };

/** Builds a program at both levels in a folder that it makes anew, and runs it each time. Throws with what a program writes to its
 * standard error if it doesn't end with the status 0. */
export async function runForeign({ name, folder, root, c, cOptions = [], libraries = [], variadics, isQuiet = false }: ForeignProgram, work: string): Promise<void> {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  const toolchain = developmentToolchain();
  const own = join(work, `${name}.bodies`);
  await compileToMir(toolchain, { name, folder, root, options: ['--cfg-target', 'aarch64-macos', '--edition', `${name}/2024`], bodies: own });
  const bodies = [...LIBRARY_CRATES.map((crate) => join(toolchain.library, `${crate}.bodies`)), own];
  const modules = join(work, 'modules');
  await translateModules(ensureTranslator(), name, modules, bodies, new Map([...systemVariadics(), ...(variadics ?? [])]));
  const compiled = c.length === 0 ? [] : (await compileC(c, cOptions, join(work, 'c'))).objects;
  for (const level of LEVELS) {
    const { objects } = await compileModules(modules, level, join(work, level));
    const out = join(work, `${name}-${level}`);
    await linkProgram({ name, inputs: [...objects, ...compiled, ...developmentRuntime(), ...libraries.map((library) => `-l${library}`)], level, out });
    await runMeasured(out, [], { limits: LIMITS, isQuiet });
  }
}
