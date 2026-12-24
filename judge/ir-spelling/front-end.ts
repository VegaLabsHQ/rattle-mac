/* Has the compiler write the MIR of all crates of a manifest, for judges that read it. `vrc` does the same for a build, and keeps the
 * files to itself. */
import { dirname, join } from 'node:path';
import { runMeasured } from '../../chain/lib/measure.ts';
import { LIBRARY_CRATES, type Toolchain } from '../../chain/toolchain.ts';
import { isObject, readObject } from '../lib/json.ts';

/** A crate of a manifest, as far as it matters here. */
interface Crate {
  readonly name: string;
  readonly root: string;
  readonly dependencies: readonly string[];
  /** The options that say how it is compiled, as `crate_options` of `vrc` has them */
  readonly options: readonly string[];
}

/** A program that was compiled to MIR. */
export interface Program {
  /** The crate with its `main` */
  readonly name: string;
  /** The files with the MIR of its own crates */
  readonly bodies: readonly string[];
}

function texts(value: unknown): string[] {
  return Array.isArray(value) ? value.map(String) : [];
}

function readCrate(file: string, value: unknown): Crate {
  if (!isObject(value)) throw new Error(`${file} has a crate that isn't an object`);
  const { name, root, edition, env } = value;
  if (typeof name !== 'string' || typeof root !== 'string' || typeof edition !== 'number') throw new Error(`${file} has a crate without a name, a root or an edition`);
  if (!isObject(env) || Object.keys(env).length > 0) throw new Error(`${file}: this passes on no variables, which ${name} has`);
  const features = texts(value['features']).flatMap((feature) => ['--feature', `${name}/${feature}`]);
  const plain = value['debugAssertions'] === false ? ['--no-debug-assertions', name] : [];
  return { name, root, dependencies: texts(value['dependencies']), options: ['--cfg-target', 'aarch64-macos', '--edition', `${name}/${edition}`, ...features, ...plain] };
}

/** Compiles the program of a manifest, and writes the files of its crates to a folder. Each crate waits for those that it uses. */
export async function compileProgram({ rattle, library }: Toolchain, file: string, out: string): Promise<Program> {
  const { program, crates: listed } = readObject(file);
  if (typeof program !== 'string' || !Array.isArray(listed)) throw new Error(`${file} has no program or no crates`);
  const crates = new Map(listed.map((value) => readCrate(file, value)).map((crate) => [crate.name, crate]));
  const isOfLibrary = (name: string): boolean => LIBRARY_CRATES.some((it) => it === name);
  const bodiesOf = (name: string): string => join(out, `${name}.bodies`);
  // The compiler writes both at once only to files with these extensions, and those of a toolchain have others.
  const interfaceOf = (name: string): string[] => {
    const [own, layouts] = isOfLibrary(name) ? [`${name}.interface`, `${name}.codegen-interface`] : [`${name}.rti`, `${name}.rtc`];
    const folder = isOfLibrary(name) ? library : out;
    return ['--interface', join(folder, own), '--codegen-interface', join(folder, layouts)];
  };
  const started = new Map<string, Promise<void>>();
  const compile = (name: string): Promise<void> => {
    const crate = crates.get(name);
    if (crate === undefined) throw new Error(`${file} has no crate ${name}`);
    const known = started.get(name);
    if (known !== undefined) return known;
    const { root, dependencies, options } = crate;
    const run = async (): Promise<void> => {
      await Promise.all(dependencies.filter((own) => !isOfLibrary(own)).map(compile));
      const step = (kind: string, outputs: readonly string[]): Promise<unknown> =>
        runMeasured(rattle, [kind, '--library-crates', LIBRARY_CRATES.join(','), '--crate-name', name, ...outputs, ...options, ...dependencies.flatMap(interfaceOf), root], { cwd: dirname(file) });
      await step('interface', ['--output', join(out, `${name}.rti`), '--codegen-output', join(out, `${name}.rtc`)]);
      await step('bodies', ['--output', bodiesOf(name)]);
    };
    const running = run();
    started.set(name, running);
    return running;
  };
  await Promise.all([...crates.keys()].map(compile));
  return { name: program, bodies: [...crates.keys()].map(bodiesOf) };
}
