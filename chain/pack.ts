/* Gets the reference pack and checks every byte. The pack is what an x86-64 computer built from the unchanged official
 * source: the official compiler, the files that its stages 2 and 5 wrote, and a few that the build makes on the way.
 * usage: node chain/pack.ts
 * chain/hosted/ makes the pack. The first run here writes its hashes to pins/pins.json, but only if its compiler is the
 * pinned one. A folder that is already there is only checked. */
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { type CompilerPin, type PackArchive, type PackPin, readPins, writePin } from '../pins/pins.ts';
import { describeFolder, isFilled, requireSame } from './lib/folder.ts';
import { describeFile, type Download, downloadPinned, downloadRelease } from './lib/release.ts';
import { run } from './lib/run.ts';
import { sha256 } from './lib/sha256.ts';

/** What the official build compiles. */
export interface PackCounts {
  readonly crates: number;
  /** The programs in `tests/first_programs`. */
  readonly programs: number;
}

/** Which pack to get and where to put it. */
export interface PackRequest {
  readonly pack: PackPin;
  readonly compiler: CompilerPin;
  readonly counts: PackCounts;
  /** The folder that gets a folder for each pack. */
  readonly cache: string;
  readonly download: Download;
}

/** A pack that is in its folder. */
export interface CheckedPack {
  readonly folder: string;
  readonly archive: PackArchive;
  readonly downloads: number;
}

const CACHE = join(homedir(), '.cache/vega');

/** The list in a pack, as `sha256sum` writes it. */
const LIST = 'SHA256SUMS';

const OFFICIAL_COUNTS: PackCounts = { crates: 209, programs: 26 };

/** What stage 2 and stage 5 write for a crate. */
const STAGE_2_KINDS: readonly string[] = ['interface', 'codegen-interface', 'object'];
const STAGE_5_KINDS: readonly string[] = [...STAGE_2_KINDS, 'bodies'];

/** What is in a pack beside the files of the crates, of the programs and of the notices. */
const SINGLE_FILES: readonly string[] = [
  'rattle',
  'image',
  'stage2/antt.shims',
  'stage2/rattle.imports',
  'stage5/rattle',
  'generated/backend/abi/tables/listings/src/lib.rt',
  'generated/proving/logic-hashes/src/lib.rt',
  'generated/cli/source-hash/src/lib.rt',
  'call-table/src/Lib.antt',
  'notices/README.md',
];

function folderOf(archiveHash: string, cache: string): string {
  return join(cache, `rattle-ref-${archiveHash.slice(0, 12)}`);
}

/** The folder that every tool here reads the pack from. */
export function packFolder(): string {
  const { archive } = readPins().pack;
  if (archive === null) throw new Error('pins.json has no reference pack yet. Run: node chain/pack.ts');
  return folderOf(archive.sha256, CACHE);
}

function parseList(list: string): Map<string, string> {
  return new Map(
    list
      .split('\n')
      .filter((line) => line !== '')
      .map((line) => {
        const [, hash, path] = /^([0-9a-f]{64}) {2}(.+)$/.exec(line) ?? [];
        if (hash === undefined || path === undefined) throw new Error(`${LIST} has a line that is not a hash and a path: ${line}`);
        return [path, hash];
      }),
  );
}

/** The names of the files in a folder that end with an extension, without it. */
function namesIn(paths: readonly string[], folder: string, extension: string): string[] {
  return paths.filter((path) => path.startsWith(folder) && path.endsWith(extension)).map((path) => path.slice(folder.length, -extension.length));
}

/** Throws unless a list has all that a pack is for, nothing else from the two stages, and the pinned compiler. */
function requireComplete(listed: ReadonlyMap<string, string>, { compiler, counts }: PackRequest): void {
  const paths = [...listed.keys()];
  const crates = namesIn(paths, 'stage5/', '.interface');
  const programs = namesIn(paths, 'first_programs/', '.bodies');
  if (crates.length !== counts.crates || programs.length !== counts.programs) {
    throw new Error(`the pack has ${crates.length} crates and ${programs.length} programs, and not ${counts.crates} and ${counts.programs}`);
  }
  const wanted = new Set([
    ...SINGLE_FILES,
    ...crates.flatMap((crate) => [...STAGE_2_KINDS.map((kind) => `stage2/${crate}.${kind}`), ...STAGE_5_KINDS.map((kind) => `stage5/${crate}.${kind}`)]),
  ]);
  const absent = [...wanted].filter((path) => !listed.has(path));
  if (absent.length > 0) throw new Error(`the pack lacks ${absent.join(', ')}`);
  const other = paths.filter((path) => /^stage[25]\//.test(path) && !wanted.has(path));
  if (other.length > 0) throw new Error(`the pack has files that the build does not write: ${other.join(', ')}`);
  for (const path of ['rattle', 'stage5/rattle']) {
    if (listed.get(path) !== compiler.sha256) throw new Error(`${path} of the pack has SHA-256 ${listed.get(path)}, but pins.json has ${compiler.sha256}. This is another compiler than the official one`);
  }
}

/** Throws unless a folder has exactly the files of its list, and the list is right. Gives the hash of the list. */
function checkFolder(folder: string, request: PackRequest): string {
  const list = readFileSync(join(folder, LIST), 'utf8');
  const actual = sha256(list);
  const pinned = request.pack.archive?.list ?? actual;
  if (actual !== pinned) throw new Error(`${join(folder, LIST)} has SHA-256 ${actual}, but pins.json has ${pinned}. This is another pack than the pinned one`);
  const listed = parseList(list);
  requireComplete(listed, request);
  const found = describeFolder(folder, (_kind, bytes) => sha256(bytes));
  found.delete(LIST);
  requireSame(folder, listed, found);
  return actual;
}

/** Downloads the pack, checks it and moves it to its folder. */
function unpack(request: PackRequest): CheckedPack {
  const { pack, cache, download } = request;
  const work = mkdtempSync(join(tmpdir(), 'vega-pack-'));
  const partial = join(cache, `rattle-ref.partial-${process.pid}`);
  try {
    const name = `rattle-${pack.release}.tar.xz`;
    if (pack.archive === null) download(pack, name, work);
    else downloadPinned(download, pack, pack.archive, work);
    const archive = describeFile(join(work, name));
    mkdirSync(partial, { recursive: true });
    run('tar', ['-xJf', join(work, name), '-C', partial]);
    const list = checkFolder(partial, request);
    const folder = folderOf(archive.sha256, cache);
    // The folder is there without a pin after a run that stopped before it wrote the pin, or one in another worktree.
    if (!isFilled(folder)) renameSync(partial, folder);
    else if (checkFolder(folder, request) !== list) throw new Error(`${folder} is not what ${name} holds. Remove it and run this again: chmod -R u+w '${folder}' && rm -r '${folder}'`);
    return { folder, archive: { ...archive, list }, downloads: 1 };
  } finally {
    rmSync(work, { recursive: true, force: true });
    rmSync(partial, { recursive: true, force: true });
  }
}

/** Checks the pack that is in its folder, if it is there. */
function findPack(request: PackRequest): CheckedPack | undefined {
  const { archive } = request.pack;
  if (archive === null) return undefined;
  const folder = folderOf(archive.sha256, request.cache);
  if (!isFilled(folder)) return undefined;
  checkFolder(folder, request);
  return { folder, archive, downloads: 0 };
}

/** Gets the pack unless it is there, checks every file of it and makes all of it read-only. */
export function ensurePack(request: PackRequest): CheckedPack {
  const checked = findPack(request) ?? unpack(request);
  run('chmod', ['-R', 'a-w', checked.folder]);
  return checked;
}

/** Gets the pinned pack unless it is there, and checks every file of it. */
export function ensurePinnedPack(): CheckedPack {
  const { pack, compiler } = readPins();
  return ensurePack({ pack, compiler, counts: OFFICIAL_COUNTS, cache: CACHE, download: downloadRelease });
}

if (import.meta.main) {
  const { pack, compiler } = readPins();
  const { folder, archive, downloads } = ensurePinnedPack();
  if (pack.archive === null) writePin('pack', { ...pack, archive });
  const { crates } = OFFICIAL_COUNTS;
  console.log(`pack: ${crates * STAGE_2_KINDS.length + 1} files of stage 2 and ${crates * STAGE_5_KINDS.length + 1} of stage 5 are right in ${folder}`);
  console.log(`compiler ${compiler.sha256}`);
  console.log(`${downloads} downloads`);
}
