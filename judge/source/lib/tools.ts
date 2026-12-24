/* Builds what the judge of sources runs besides the two compilers: the official generator and interpreter, and the parts in C. */
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { type CrateSources, crateSources, type OfficialCrate, officialCrates } from '../../../chain/crates.ts';
import { compileC, linkProgram } from '../../../chain/lib/clang.ts';
import { inParallel } from '../../../chain/lib/measure.ts';
import { sha256 } from '../../../chain/lib/sha256.ts';
import { DEVELOPMENT_TOOLCHAIN, LIBRARY_CRATES, type Toolchain, toolchainIn } from '../../../chain/toolchain.ts';
import { buildProgram } from '../../lib/build.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { libraryOptions, runStep } from './compilers.ts';

/** The paths of what the judge runs, and of what every program gets. */
export interface Tools {
  /** The official generator of random programs */
  readonly generate: string;
  /** `interpret/src/main.rt` */
  readonly interpret: string;
  /** `parts/cases.c` */
  readonly cases: string;
  /** What is linked into every program, and its source */
  readonly end: { readonly object: string; readonly source: string };
  /** The official module that the random programs build on */
  readonly support: string;
  /** The MIR of the standard library, a file for each crate */
  readonly library: readonly string[];
  readonly toolchain: Toolchain;
}

const SOURCE = join(REPOSITORY, 'judge/source');

/** The folder for all that this judge makes. */
export const WORK: string = join(REPOSITORY, 'build/source');

/** The crates of the official compiler that the interpreter's program names. Those below them come with them. */
const USED = ['compiler/base', 'compiler/cli/header:file_header', 'compiler/encoding', 'compiler/limits', 'compiler/mir', 'compiler/interpreter', 'compiler/backend/runtime', 'compiler/backend/codegen', 'compiler/backend/bodies:mir_library'];

/** What a manifest has for each crate. */
const COMMON = { edition: 2024, features: [], env: {}, debugAssertions: true, library: false };

/** The folders in that of a manifest that lead to the official sources and to those that the bootstrap generates. */
const [OFFICIAL, GENERATED] = ['official', 'generated'];

function describeOfficial({ name, root, dependencies }: OfficialCrate): object {
  const made = 'build/compiler/';
  return { ...COMMON, name, root: root.startsWith(made) ? join(GENERATED, root.slice(made.length)) : join(OFFICIAL, root), dependencies };
}

/** Writes the manifest of a program that uses official crates to a new folder, and gives its path. */
function writeManifest(folder: string, sources: CrateSources, program: string, crates: readonly object[]): string {
  mkdirSync(folder, { recursive: true });
  symlinkSync(sources.rattle, join(folder, OFFICIAL));
  symlinkSync(sources.generated, join(folder, GENERATED));
  const manifest = { format: 1, program, target: 'aarch64-macos', minimumSystem: '14.4', crates, link: { c: [], frameworks: [], archives: [], bundle: null }, axioms: [] };
  const file = join(folder, 'vrc.json');
  writeFileSync(file, `${JSON.stringify(manifest, null, 1)}\n`);
  return file;
}

/** Makes all tools in a new folder. */
async function buildTools(folder: string, vrc: string, toolchain: Toolchain): Promise<void> {
  const sources = crateSources();
  const official = new Map(USED.flatMap((label) => officialCrates(sources, label)).map((crate) => [crate.name, crate]));
  const library = new Set<string>(LIBRARY_CRATES);
  const below = [...official.values()].filter(({ name }) => !library.has(name));
  symlinkSync(join(SOURCE, 'interpret'), join(folder, 'interpret'));
  const interpret = { ...COMMON, name: 'source_interpret', root: '../interpret/src/main.rt', dependencies: ['core', 'access', 'alloc', 'std', ...USED.map((label) => official.get(label.slice(Math.max(label.lastIndexOf('/'), label.lastIndexOf(':')) + 1))?.name)] };
  const generate = { ...COMMON, name: 'random_program', root: join(OFFICIAL, 'tests/random/src/main.rt'), dependencies: ['core', 'access', 'std'] };
  for (const [program, crates] of [['source_interpret', [...below.map(describeOfficial), interpret]], ['random_program', [generate]]] as const) {
    await buildProgram({ manifest: writeManifest(join(folder, `${program}-crate`), sources, program, crates), level: 'O3', out: join(folder, program) }, vrc);
  }
  const { objects } = await compileC([join(SOURCE, 'parts/cases.c'), join(SOURCE, 'parts/end.c')], ['-Wall', '-Wextra', '-Werror'], join(folder, 'objects'));
  await linkProgram({ name: 'cases', inputs: objects.filter((path) => path.endsWith('cases.o')), level: 'O2', out: join(folder, 'cases') });
  mkdirSync(join(folder, 'library'));
  const crates = officialCrates(sources, 'library/std');
  await inParallel(crates, LIBRARY_CRATES.length, ({ name, root, dependencies }) => runStep(toolchain, 'mir', ['--crate-name', name, '--output', join(folder, 'library', `${name}.mir`), ...libraryOptions(toolchain, dependencies), root], sources.rattle));
}

/** Gives the tools, and makes them if there are none for this `vrc` and these sources. */
export async function ensureTools(vrc: string): Promise<Tools> {
  const inputs = [vrc, join(DEVELOPMENT_TOOLCHAIN, 'bin/rattle'), ...['interpret/src/main.rt', 'parts/cases.c', 'parts/end.c', 'lib/tools.ts'].map((file) => join(SOURCE, file))];
  const folder = join(WORK, `tools-${sha256(inputs.map((file) => sha256(readFileSync(file))).join('')).slice(0, 16)}`);
  const toolchain = toolchainIn(DEVELOPMENT_TOOLCHAIN);
  if (!existsSync(folder)) {
    const partial = `${folder}.partial-${process.pid}`;
    rmSync(partial, { recursive: true, force: true });
    mkdirSync(partial, { recursive: true });
    try {
      await buildTools(partial, vrc, toolchain);
      renameSync(partial, folder);
    } finally {
      rmSync(partial, { recursive: true, force: true });
    }
  }
  return {
    generate: join(folder, 'random_program'),
    interpret: join(folder, 'source_interpret'),
    cases: join(folder, 'cases'),
    end: { object: join(folder, 'objects/end.o'), source: join(SOURCE, 'parts/end.c') },
    support: join(crateSources().rattle, 'tests/random/support.rt'),
    library: LIBRARY_CRATES.map((name) => join(folder, 'library', `${name}.mir`)),
    toolchain,
  };
}
