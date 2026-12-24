/* Makes the proof checker AnTT into the static library that the native compiler links.
 * usage: node chain/antt.ts
 * It takes about 10 GB of memory for some minutes, so the result is kept in ~/.cache/vega/rattle-store/antt/, in a folder
 * that is named by the hash of all that decides it. Every worktree with the same inputs uses the same library. */
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { appleTools, ensurePinnedApple } from '../pins/apple.ts';
import { type Pins, readPins } from '../pins/pins.ts';
import { anttCargoArgs, officialFolder } from './fetch.ts';
import { nightlyTools } from './lib/crates.ts';
import { applyPatch, cloneFolder } from './lib/folder.ts';
import { runHeavy, withHeavyLock } from './lib/heavy.ts';
import { describeCost } from './lib/measure.ts';
import { run } from './lib/run.ts';
import { sha256 } from './lib/sha256.ts';
import { packFolder } from './pack.ts';

const REPOSITORY = join(import.meta.dirname, '..');
const STORE = join(homedir(), '.cache/vega/rattle-store/antt');
const LIBRARY = 'libantt_link.a';
const PATCH = 'patches/antt-macos.patch';

/** Our crate around AnTT, by the paths that its files have in a build. */
const LINK_FILES = ['Cargo.toml', 'Cargo.lock', 'src/lib.rs', 'facade/Cargo.toml'];

/** What the final step takes, with some room. */
const MEMORY = 10.5e9;

const CARGO_ARGUMENTS = ['build', '--quiet', '--release', '--locked', '--offline'];

/** Where the inputs of the library come from. */
export interface AnttSources {
  /** This repository, for our crate and the patch */
  readonly repository: string;
  readonly official: string;
  readonly pack: string;
  readonly pins: Pick<Pins, 'official' | 'tools' | 'apple'>;
}

/** Everything that decides the library, except the paths of the tools. */
export interface AnttInputs {
  /** The definitions of the functions that the compiler calls. Each name ends with a hash of the definition, so a compiler that needs
   * another one can't be linked with the library */
  readonly shims: string;
  readonly arguments: readonly string[];
  readonly variables: Readonly<Record<string, string>>;
  /** The hashes and versions of the rest */
  readonly others: Readonly<Record<string, string>>;
}

/** The flags that the official build gives the Rust compiler for AnTT. */
function officialFlags(official: string): string {
  const flags = readFileSync(join(official, 'rattle/bazel/rust.bzl'), 'utf8').match(/-C[^"]*/g);
  if (flags === null) throw new Error('bazel/rust.bzl has no flags');
  return flags.join(' ');
}

/** Finds what decides the library. */
export function anttInputs({ repository, official, pack, pins }: AnttSources): AnttInputs {
  const { official: source, tools, apple } = pins;
  if (apple === null) throw new Error('pins.json has no copy of the Apple tools yet. Run: node pins/apple.ts');
  const own = LINK_FILES.map((file): [string, string] => [file, sha256(readFileSync(join(repository, 'antt-link', file)))]);
  return {
    shims: readFileSync(join(pack, 'stage2/antt.shims'), 'utf8'),
    arguments: CARGO_ARGUMENTS,
    // mimalloc has the time of its compilation in it, for which clang then takes this one.
    variables: { RUSTFLAGS: officialFlags(official), RUSTC_WRAPPER: '', MACOSX_DEPLOYMENT_TARGET: tools.minimumMacos, SOURCE_DATE_EPOCH: '0' },
    others: { source: source.tree, patch: sha256(readFileSync(join(repository, PATCH))), nightly: tools.nightly, apple: apple.sha256, ...Object.fromEntries(own) },
  };
}

/** The name of the folder in the store that has the library of these inputs. */
export function anttKey(inputs: AnttInputs): string {
  return sha256(JSON.stringify(inputs));
}

/** Puts the crate, the sources that it names and the shims into a folder. AnTT is inside the crate's workspace, since cargo hashes
 * the path of a crate into its symbols, and only a path inside the workspace is the same on every computer. */
function layOut(folder: string, official: string, shims: string): void {
  for (const file of LINK_FILES) cpSync(join(REPOSITORY, 'antt-link', file), join(folder, file));
  cloneFolder(join(official, 'antt'), join(folder, 'antt'));
  cloneFolder(join(official, 'rattle/compiler/antt-facade/src'), join(folder, 'facade/src'));
  applyPatch(folder, join(REPOSITORY, PATCH));
  writeFileSync(join(folder, 'src/antt.shims'), shims);
}

/** A cargo home that has the crates which `chain/fetch.ts` got, and no settings of the user. */
function plainCargoHome(folder: string): string {
  const own = process.env['CARGO_HOME'] ?? join(homedir(), '.cargo');
  mkdirSync(folder);
  symlinkSync(join(own, 'registry'), join(folder, 'registry'));
  return folder;
}

/** Builds the library into a new folder of the store. */
async function build(official: string, inputs: AnttInputs, stored: string): Promise<void> {
  // Cargo also reads the settings in every folder above the one that it builds, so this is outside the user's own.
  const work = mkdtempSync(join(tmpdir(), 'vega-antt-'));
  const partial = `${stored}.partial-${process.pid}`;
  const { clang, bin, sdk } = appleTools(ensurePinnedApple().folder);
  const { cargo, env } = nightlyTools();
  try {
    const folder = join(work, 'antt-link');
    layOut(folder, official, inputs.shims);
    const cost = await runHeavy(MEMORY, cargo, [...inputs.arguments, ...anttCargoArgs(official)], {
      cwd: folder,
      // Nothing else of the caller's variables gets here, so that everyone's library is the same.
      env: {
        ...env,
        ...inputs.variables,
        PATH: '/usr/bin:/bin',
        HOME: homedir(),
        TMPDIR: tmpdir(),
        CARGO_HOME: plainCargoHome(join(work, 'cargo-home')),
        CC: clang,
        AR: join(bin, 'ar'),
        SDKROOT: sdk,
        CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER: clang,
      },
    });
    console.log(`antt: ${describeCost(cost)}`);
    mkdirSync(partial, { recursive: true });
    copyFileSync(join(folder, 'target/release', LIBRARY), join(partial, LIBRARY));
    writeFileSync(join(partial, 'inputs.json'), `${JSON.stringify({ ...inputs, shims: sha256(inputs.shims) }, null, 2)}\n`);
    renameSync(partial, stored);
    run('chmod', ['-R', 'a-w', stored]);
  } finally {
    rmSync(work, { recursive: true, force: true });
    rmSync(partial, { recursive: true, force: true });
  }
}

/** Finds what decides the library of this worktree, and the folder of the store that is for it. */
function findInputs(): { readonly inputs: AnttInputs; readonly stored: string } {
  const inputs = anttInputs({ repository: REPOSITORY, official: officialFolder(), pack: packFolder(), pins: readPins() });
  return { inputs, stored: join(STORE, anttKey(inputs)) };
}

/** Throws unless a worktree has built the library with the same inputs, so that `ensureAntt` takes no time. For the judge, which gives
 * its items less time and memory than that build may take. */
export function requireAntt(): void {
  if (!existsSync(findInputs().stored)) throw new Error("the library of the proof checker isn't built yet with these inputs. Run: node chain/native.ts compiler");
}

/** Gives the library, and builds it if no worktree has done so with the same inputs. */
export async function ensureAntt(): Promise<string> {
  const { inputs, stored } = findInputs();
  if (!existsSync(stored)) {
    await withHeavyLock('antt', async () => {
      // Another worktree may have built it while this one waited.
      if (!existsSync(stored)) await build(officialFolder(), inputs, stored);
    });
  }
  // `vrc clean` leaves the libraries that were used last.
  const now = new Date();
  utimesSync(stored, now, now);
  return join(stored, LIBRARY);
}

if (import.meta.main) {
  const library = await ensureAntt();
  console.log(`${library} has ${statSync(library).size} bytes and SHA-256 ${sha256(readFileSync(library))}`);
}
