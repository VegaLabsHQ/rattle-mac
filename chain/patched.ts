/* Builds the compiler of the official source with our patches, and puts it into the toolchain of this worktree.
 * usage: node chain/patched.ts [--compare] [--jobs COUNT]
 * The official compiler builds it first. Then it builds itself twice, and those two builds have to be the same, byte for byte. Of
 * its own crates without `unsafe`, LLVM is told what they borrow, as it is of those of any program.
 * With `--compare` it also compiles each crate that no patch can reach to x86-64 code, and compares all files of those with the
 * reference pack. Only the first line of a file may differ, which names the compiler. */
import { mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';
import { readPins } from '../pins/pins.ts';
import { type CrateSources, crateSources, type OfficialCrate, officialCrates, sourceFile } from './crates.ts';
import { applyPatch, cloneFolder, describeFolder, differences } from './lib/folder.ts';
import { type Cost, describeCost, measureTogether } from './lib/measure.ts';
import { run } from './lib/run.ts';
import { sha256 } from './lib/sha256.ts';
import { buildNative, buildOfficial } from './native.ts';
import { packFolder } from './pack.ts';
import { compareWith, layOut, type OfficialStep, officialSteps, readJobs, runStep, runSteps } from './reproduce.ts';
import { DEVELOPMENT_TOOLCHAIN, type ToolchainParts, writeToolchain } from './toolchain.ts';

/** The crates that the patches can have an effect on. */
export interface Reach {
  /** Those that differ from the official ones themselves */
  readonly changed: readonly string[];
  /** The others that depend on one of those, even indirectly */
  readonly above: readonly string[];
}

const REPOSITORY = join(import.meta.dirname, '..');
const PATCHES = join(REPOSITORY, 'patches');
const WORK = join(REPOSITORY, 'build/patched');

/** The builds after the one of the official compiler, whose names are those of their folders. The official compiler makes the first,
 * and knows none of the options of the patches. */
const BUILDS = [
  { name: 'first', hasReferences: false },
  { name: 'second', hasReferences: true },
  { name: 'third', hasReferences: true },
] as const;

/** The crate that has the hash of all others' sources. */
const HASH_CRATE = 'compiler_source';

const HASH_DIGITS = 16;

/** The patches of the compiler, in the order in which they are applied. The one of the proof checker has no number. */
export function compilerPatches(): string[] {
  return readdirSync(PATCHES).filter((file) => /^\d{4}-.*\.patch$/.test(file)).toSorted().map((file) => join(PATCHES, file));
}

/** A line for each source of a crate, with its hash and its path, as the official `bazel/hash_sources.sh` has them. */
function sourceLines(sources: CrateSources, { root }: OfficialCrate): string[] {
  const folder = dirname(root);
  const place = sourceFile(sources, folder);
  const files = readdirSync(place, { recursive: true, encoding: 'utf8' }).filter((path) => path.endsWith('.rt'));
  // Some are links to files of `third_party/`, whose text counts.
  return files.map((path) => `${sha256(readFileSync(join(place, path)))}  ${join(folder, path).replace(/^build\//, '')}\n`);
}

/** The hash of a compiler's source, as `hash_compiler` in the official `bootstrap/steps.sh` takes it. The compiler writes it into the
 * first line of each file, and reads no file that has another. */
export function sourceHash(sources: CrateSources): string {
  const crates = officialCrates(sources).filter(({ name }) => name !== HASH_CRATE);
  return sha256(crates.flatMap((crate) => sourceLines(sources, crate)).toSorted().join('')).slice(0, HASH_DIGITS);
}

/** Makes a copy of the official sources with patches in it, and with the hash that it then has. */
export function patchSources(folder: string, patches: readonly string[]): CrateSources {
  const official = crateSources();
  const own: CrateSources = { rattle: join(folder, 'rattle'), generated: join(folder, 'generated') };
  mkdirSync(own.rattle, { recursive: true });
  // The patches only change files of the compiler. Git refuses one that changes others, since those are behind a link.
  for (const entry of readdirSync(official.rattle)) {
    if (entry === 'compiler') cloneFolder(join(official.rattle, entry), join(own.rattle, entry));
    else symlinkSync(join(official.rattle, entry), join(own.rattle, entry));
  }
  cloneFolder(official.generated, own.generated);
  // The paths in a patch start with `rattle/`, as they do in the official repository.
  for (const patch of patches) applyPatch(folder, patch);
  const quote = join(official.rattle, 'compiler/cli/source-hash/quote.sh');
  writeFileSync(join(own.generated, 'cli/source-hash/src/lib.rt'), run('/bin/sh', [quote], { input: sourceHash(own) }));
  return own;
}

/** All that a compiler is given of a crate itself: its sources, and what its build file says. */
function describeCrate(sources: CrateSources, crate: OfficialCrate): string {
  return JSON.stringify([crate, sourceLines(sources, crate)]);
}

/** Finds the crates that differ, and all that are above them. */
export function reachOf(official: CrateSources, patched: CrateSources): Reach {
  const before = new Map(officialCrates(official).map((crate) => [crate.name, describeCrate(official, crate)]));
  const changed = new Set<string>();
  const above = new Set<string>();
  // Each crate comes after its dependencies.
  for (const crate of officialCrates(patched)) {
    if (describeCrate(patched, crate) !== before.get(crate.name)) changed.add(crate.name);
    else if (crate.dependencies.some((name) => changed.has(name) || above.has(name))) above.add(crate.name);
  }
  return { changed: [...changed].toSorted(), above: [...above].toSorted() };
}

/** The steps that write the files of these crates in the last stage. A native compiler is made of these without the objects. */
function stepsFor(steps: readonly OfficialStep[], crates: readonly OfficialCrate[], hasObjects: boolean): OfficialStep[] {
  const kinds = ['interface', 'codegen-interface', 'bodies', ...(hasObjects ? ['object'] : [])];
  const files = new Set(crates.flatMap(({ name }) => kinds.map((kind) => `stage5/${name}.${kind}`)));
  return steps.filter(({ file }) => files.has(file));
}

/** The same step, which also writes what MIR leaves out of the functions of a crate if it writes their MIR. */
function withReferences(step: OfficialStep): OfficialStep {
  const { file, args } = step;
  const [kind, ...rest] = args;
  if (kind !== 'bodies') return step;
  return { ...step, args: [kind, '--references-output', `build/${file.replace(/bodies$/, 'references')}`, ...rest] };
}

/** Has a compiler run steps in a folder of `layOut`. Throws with what it says if it can't. */
async function compileWith(rattle: string, cwd: string, steps: readonly OfficialStep[], jobs: number, sources: string): Promise<Cost> {
  const errors: string[] = [];
  const cost = await measureTogether(1, async () => {
    const costs: Cost[] = [];
    await runSteps(steps, jobs, async (step) => {
      try {
        costs.push(await runStep(rattle, cwd, step, sources));
        return true;
      } catch (error) {
        errors.push(String(error));
        return false;
      }
    });
    return costs;
  });
  if (errors.length > 0) throw new Error(errors.join('\n'));
  return cost;
}

/** Throws unless the patched source is the pinned one, which every worktree with the same patches has. */
function requirePinned(hash: string): void {
  const { sourceHash: pinned } = readPins().patched;
  if (hash !== pinned) throw new Error(`the source with the patches has the hash ${hash}, but pins.json has ${pinned}. If a patch was meant to change, put the new hash there`);
}

/** The hash of each file that a build wrote. */
function describeBuild({ library, rattle }: ToolchainParts): Map<string, string> {
  return describeFolder(library, (_kind, bytes) => sha256(bytes)).set('the compiler', sha256(readFileSync(rattle)));
}

/** Builds the compiler with the patches until it gives itself, and puts it into the toolchain. */
async function buildPatched(jobs: number, isCompared: boolean): Promise<void> {
  rmSync(WORK, { recursive: true, force: true });
  const patches = compilerPatches();
  const sources = patchSources(join(WORK, 'source'), patches);
  const { changed, above } = reachOf(crateSources(), sources);
  console.log(`${patches.length} patches change ${changed.length} crates (${changed.join(', ')}), and ${above.length} more depend on those (${above.join(', ')})`);
  const hash = sourceHash(sources);
  requirePinned(hash);

  const crates = officialCrates(sources);
  const steps = officialSteps(crates, join(packFolder(), 'image'));
  let parts = await buildOfficial();
  let [before, after] = [new Map<string, string>(), new Map<string, string>()];
  const own = stepsFor(steps, crates, false);
  for (const { name, hasReferences } of BUILDS) {
    const cwd = layOut(join(WORK, name), sources);
    const cost = await compileWith(parts.rattle, cwd, hasReferences ? own.map(withReferences) : own, jobs, hash);
    console.log(`the ${name} build: ${describeCost(cost)} in the largest process`);
    parts = await buildNative(join(cwd, 'build/stage5'), join(WORK, name, 'native'), hasReferences);
    [before, after] = [after, describeBuild(parts)];
  }
  const problems = differences(before, after);
  if (problems !== '') throw new Error(`the last two builds in ${WORK} are not the same:\n${problems}`);
  console.log(`the last two builds are the same: the compiler and ${after.size - 1} files`);

  if (isCompared) {
    const reached = new Set([...changed, ...above]);
    const others = crates.filter(({ name }) => !reached.has(name));
    const { reason } = await compareWith(parts.rattle, layOut(join(WORK, 'compared'), sources), stepsFor(steps, others, true), { jobs, hash, sources: hash });
    if (reason !== undefined) throw new Error(`the patches have changed crates that they can't reach: ${reason}`);
    console.log(`${others.length} crates that no patch reaches have the files of the pack, but for the first line`);
  }
  const { rattle } = writeToolchain(DEVELOPMENT_TOOLCHAIN, parts);
  console.log(`${rattle} has the source hash ${hash}`);
  rmSync(WORK, { recursive: true });
}

if (import.meta.main) {
  const { values } = parseArgs({ options: { compare: { type: 'boolean', default: false }, jobs: { type: 'string' } } });
  await buildPatched(readJobs(values.jobs), values.compare);
}
