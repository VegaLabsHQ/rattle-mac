/* Writes the folders of programs whose sources are elsewhere: a manifest, and links to those. */
import { mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { officialFolder } from '../../chain/fetch.ts';
import { REPOSITORY } from '../lib/steps.ts';

/** The folder of the official tests of the border with C. */
export const OFFICIAL: string = join(officialFolder(), 'rattle/tests/ffi');

/** A program or a library, as `vrc` builds it. */
export interface Built {
  readonly name: string;
  /** The path of its root module. The folder of that has no other sources */
  readonly root: string;
  /** The crates of the standard library that it uses, besides `core` and `std` */
  readonly uses?: readonly string[];
  /** The official crates of `tests/ffi` that it uses */
  readonly beside?: readonly string[];
  /** The paths of its C files */
  readonly c: readonly string[];
  /** Whether C has the `main` */
  readonly isLibrary?: boolean;
}

/** The headers that a C file may include. */
const HEADERS = ['runtime/test/region.h'];

/** Makes the folder of a program anew, and gives the path of its manifest. */
export function layOut({ name, root, uses = [], beside = [], c, isLibrary = false }: Built, work: string): string {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(join(work, 'src'), { recursive: true });
  const link = (from: string, to: string): string => {
    symlinkSync(from, join(work, to));
    return to;
  };
  const crate = (own: string, path: string, dependencies: readonly string[], library: boolean): object => ({ name: own, root: path, dependencies, edition: 2024, features: [], env: {}, debugAssertions: true, library });
  for (const header of HEADERS) link(join(REPOSITORY, header), header.split('/').at(-1) ?? header);
  const others = beside.map((other) => crate(other, `${link(join(OFFICIAL, other, 'src'), other)}/lib.rt`, ['core', 'std'], true));
  const manifest = {
    format: 1,
    program: name,
    target: 'aarch64-macos',
    minimumSystem: '14.4',
    crates: [...others, crate(name, link(root, 'src/root.rt'), ['core', 'std', ...uses, ...beside], isLibrary)],
    link: { c: c.map((path, number) => link(path, `c${number}-${path.slice(dirname(path).length + 1)}`)), frameworks: [], archives: [], bundle: null },
    axioms: [],
  };
  const file = join(work, 'vrc.json');
  writeFileSync(file, `${JSON.stringify(manifest, null, 2)}\n`);
  return file;
}
