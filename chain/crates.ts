/* The crates of the official compiler, in the order in which its bootstrap builds them, from the official `BUILD.bazel` files.
 * usage: node chain/crates.ts [LABEL]
 * It prints a line for each crate: its label, its root module and the crates that it depends on. This gives the same as
 * `name`, `root`, `dependencies` and `crates` in `bootstrap/steps.sh`. A label is a crate's Bazel label without the
 * leading slashes, as there. */
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { officialFolder } from './fetch.ts';
import { dependenciesFirst } from './lib/order.ts';
import { packFolder } from './pack.ts';

/** The folders that hold the sources of the official crates. */
export interface CrateSources {
  /** The official `rattle/` */
  readonly rattle: string;
  /** What the bootstrap writes to `rattle/build/compiler`, which the reference pack has */
  readonly generated: string;
}

/** A crate of the official build. */
export interface OfficialCrate {
  readonly label: string;
  readonly name: string;
  /** The path of the root module from the official `rattle/`. A generated one is below `build/compiler/`. */
  readonly root: string;
  /** The names of the crates that it depends on directly, in the order in which the compiler is given them */
  readonly dependencies: readonly string[];
}

/** The crate that is the compiler. */
export const COMPILER = 'compiler/cli/rattle';

/** The crate that every other one depends on, though no build file says so. */
const CORE = 'library/core';

/** Where the bootstrap puts the generated sources, from the official `rattle/`. */
const GENERATED = 'build/compiler/';

/** Where the official sources and the generated ones are on this computer. */
export function crateSources(): CrateSources {
  return { rattle: join(officialFolder(), 'rattle'), generated: join(packFolder(), 'generated') };
}

/** Where a source is on this computer, by its path of the official build. */
export function sourceFile({ rattle, generated }: CrateSources, path: string): string {
  return path.startsWith(GENERATED) ? join(generated, path.slice(GENERATED.length)) : join(rattle, path);
}

/** The name of the crate with this label. */
export function crateName(label: string): string {
  return label.slice(Math.max(label.lastIndexOf('/'), label.lastIndexOf(':')) + 1);
}

/** The folder of a label, which leaves out the target after the colon. */
function folderOf(label: string): string {
  return label.replace(/:[^:]*$/, '');
}

function rootOf({ rattle, generated }: CrateSources, label: string): string {
  const folder = folderOf(label);
  const found = ['lib.rt', 'main.rt'].map((file) => `${folder}/src/${file}`).filter((path) => existsSync(join(rattle, path)));
  const made = folder.replace(/^compiler\//, '');
  if (made !== folder && existsSync(join(generated, made, 'src/lib.rt'))) found.push(`${GENERATED}${made}/src/lib.rt`);
  const [root, ...others] = found;
  if (root === undefined || others.length > 0) throw new Error(`the crate ${label} has ${found.length} root modules, and not one`);
  return root;
}

/** The labels of a crate's dependencies. As in the bootstrap, these are all the lines of its build file that name a target. */
function dependenciesOf({ rattle }: CrateSources, label: string): string[] {
  const text = readFileSync(join(rattle, folderOf(label), 'BUILD.bazel'), 'utf8');
  const listed = [...text.matchAll(/^ *(?:deps = \[)?"\/\/([^"\n]*)/gm)].map((match) => match[1] ?? '');
  return label === CORE ? listed : [CORE, ...listed];
}

/** Lists a crate and all those below it, each after its dependencies. */
export function officialCrates(sources: CrateSources, top: string = COMPILER): OfficialCrate[] {
  return dependenciesFirst([top], (label) => dependenciesOf(sources, label)).map((label) => ({
    label,
    name: crateName(label),
    root: rootOf(sources, label),
    dependencies: dependenciesOf(sources, label).map(crateName),
  }));
}

if (import.meta.main) {
  for (const { label, root, dependencies } of officialCrates(crateSources(), process.argv[2])) console.log(`${label} ${root} ${dependencies.join(' ')}`.trimEnd());
}
