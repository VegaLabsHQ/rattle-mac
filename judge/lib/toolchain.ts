/* What is known of the toolchain of this worktree: which sources its compiler was built from, and which result of the judge is for it.
 * Both are files in its folder, which `chain/patched.ts` makes anew. So they never outlive the programs that they are about. */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { sha256 } from '../../chain/lib/sha256.ts';
import { DEVELOPMENT_TOOLCHAIN, developmentVrc, toolchainIn } from '../../chain/toolchain.ts';
import { hashInputs, type Item, type Tier } from './items.ts';
import type { Outcome } from './result.ts';
import { REPOSITORY, runStep } from './steps.ts';

/** What the compiler, the library and the runtime are built from. `vrc` isn't among them, since whoever uses it builds it first. */
const INPUTS = ['Cargo.lock', 'Cargo.toml', 'antt-link/', 'chain/', 'patches/', 'pins/', 'runtime/', 'rust-toolchain.toml', 'translate/'];

/** The file with the hash of those. */
const BUILT_FROM = 'built-from.txt';

/** The file that `vrc prove` reads the number of a result from. */
const RESULT = 'judged.json';

const FORMAT = 1;

/** What the judge has done, as far as it decides whether that says something of a toolchain. */
export interface Judged {
  readonly tier: Tier;
  /** Whether all code was committed, so that the commit names it */
  readonly isClean: boolean;
  /** Whether only the items ran that measure time */
  readonly isQuietPart: boolean;
  /** How each item has ended */
  readonly results: readonly Outcome['result'][];
}

/** Whether a toolchain may be said to have passed. The tier `quick` leaves out what tests a compiler as a whole. */
export function isTelling({ tier, isClean, isQuietPart, results }: Judged): boolean {
  return tier !== 'quick' && isClean && !isQuietPart && results.length > 0 && results.every((result) => result === 'pass');
}

/** Whether the compiler in a folder was built from sources with this hash. */
export function isBuiltFrom(folder: string, hash: string): boolean {
  const file = join(folder, BUILT_FROM);
  return existsSync(file) && readFileSync(file, 'utf8') === hash;
}

/** Builds the compiler, and notes what from. The options are those of `chain/patched.ts`. Gives what that wrote. */
export async function buildToolchain(options: readonly string[] = []): Promise<string> {
  const hash = sourcesNow();
  const output = await runStep(process.execPath, ['chain/patched.ts', ...options]);
  if (sourcesNow() !== hash) throw new Error('the sources of the compiler changed while it was built. Run this again');
  writeFileSync(join(DEVELOPMENT_TOOLCHAIN, BUILT_FROM), hash);
  return output;
}

/** The hash of what a compiler of this worktree is built from now. */
export function sourcesNow(): string {
  return hashInputs(REPOSITORY, INPUTS);
}

/** Whether the compiler in a folder was built from the sources that are there now. */
function isCurrent(folder: string = DEVELOPMENT_TOOLCHAIN): boolean {
  return isBuiltFrom(folder, sourcesNow());
}

/** Gives the path of this worktree's `vrc`, in a toolchain whose compiler is built from the sources that are there now. */
export async function currentVrc(): Promise<string> {
  if (!isCurrent()) await buildToolchain();
  return developmentVrc();
}

/** Builds the toolchain before an item runs that may use it, unless it is from the sources that are there now. A pass is stored for those,
 * so it must not come from a compiler of others. An item that reads nothing of `chain/` has no use for a compiler. */
export async function prepareToolchain({ inputs }: Pick<Item, 'inputs'>, folder: string = DEVELOPMENT_TOOLCHAIN, build: () => Promise<unknown> = buildToolchain): Promise<void> {
  if (!inputs.includes('chain/') || isCurrent(folder)) return;
  console.log(`the compiler in ${folder} is from other sources than these, so it is built first`);
  await build();
}

/** What `vrc prove` reads: the commit whose items have passed, and which programs that says something of. */
export function resultText({ rattle, vrc }: { readonly rattle: string; readonly vrc: string }, commit: string, tier: Tier): string {
  const hash = (file: string): string => sha256(readFileSync(file));
  return `${JSON.stringify({ format: FORMAT, commit, tier, compiler: hash(rattle), vrc: hash(vrc) }, null, 2)}\n`;
}

/** Writes into the toolchain of this worktree that all items of a tier have passed for a commit. Does nothing if the compiler there was built
 * from other sources, as it may be when all passes were stored ones. */
export function noteResult(commit: string, tier: Tier): void {
  if (!isCurrent()) return;
  const { rattle } = toolchainIn(DEVELOPMENT_TOOLCHAIN);
  writeFileSync(join(DEVELOPMENT_TOOLCHAIN, RESULT), resultText({ rattle, vrc: developmentVrc() }, commit, tier));
}
