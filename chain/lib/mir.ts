/* Compiles crates to MIR, for tests that compare that or that need other options than a program has. `vrc` compiles all other
 * programs. */
import { join } from 'node:path';
import { LIBRARY_CRATES, type Toolchain } from '../toolchain.ts';
import { runMeasured } from './measure.ts';

/** What a crate is compiled from. */
export interface CrateRequest {
  readonly name: string;
  /** The folder from which the path of the root module is. MIR has that path too. */
  readonly folder: string;
  readonly root: string;
  /** More options of the compiler */
  readonly options?: readonly string[];
  /** The crates of the standard library that it uses. They are `core` and `std` if this is left out */
  readonly library?: readonly string[];
  /** The other crates that it uses */
  readonly crates?: readonly CrateInterface[];
}

export interface MirRequest extends CrateRequest {
  /** The file to write */
  readonly bodies: string;
  /** The file for what MIR leaves out of the functions, if that is wanted. Only a compiler with our patches writes it */
  readonly references?: string;
}

/** The files that a crate is checked and laid out by where others use it. */
export interface CrateInterface {
  readonly types: string;
  readonly layouts: string;
}

async function compile({ rattle, library }: Toolchain, step: string, request: CrateRequest, outputs: readonly string[]): Promise<void> {
  const { name, folder, root, options = [], library: named = ['core', 'std'], crates = [] } = request;
  const standard = named.map((crate) => ({ types: join(library, `${crate}.interface`), layouts: join(library, `${crate}.codegen-interface`) }));
  const used = [...standard, ...crates].flatMap(({ types, layouts }) => ['--interface', types, '--codegen-interface', layouts]);
  await runMeasured(rattle, [step, '--library-crates', LIBRARY_CRATES.join(','), '--crate-name', name, ...outputs, ...options, ...used, root], { cwd: folder });
}

/** Has the compiler of a toolchain write the MIR of a crate. Throws with its errors if it can't. */
export function compileToMir(toolchain: Toolchain, request: MirRequest): Promise<void> {
  const { bodies, references } = request;
  return compile(toolchain, 'bodies', request, ['--output', bodies, ...(references === undefined ? [] : ['--references-output', references])]);
}

/** Writes what other crates need of a crate. */
export function compileInterface(toolchain: Toolchain, request: CrateRequest, { types, layouts }: CrateInterface): Promise<void> {
  return compile(toolchain, 'interface', request, ['--output', types, '--codegen-output', layouts]);
}
