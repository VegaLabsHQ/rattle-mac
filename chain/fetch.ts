/* Gets the pinned official Rattle source and the crates that its proof checker AnTT needs, and checks every byte.
 * usage: node chain/fetch.ts [--from public|mirror] [--into FOLDER]
 * The source comes from the public repository, and from our own mirror if that no longer has the commit.
 * A folder that is already there is only checked. Beside FOLDER are FOLDER.tree, the list of its files, and
 * FOLDER.crates, which exists only when the crates came from the mirror. */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { type MirrorPin, type OfficialPin, readPins } from '../pins/pins.ts';
import { cachedCrate, checkCached, checkVendored, lockedCrates, nightlyCargo } from './lib/crates.ts';
import { describeFolder, isFilled, requireSame, sealFolders } from './lib/folder.ts';
import { describeAsGit, parseTreeList, type TreeFile, treeId } from './lib/git-objects.ts';
import { type Download, downloadPinned, downloadRelease } from './lib/release.ts';
import { run } from './lib/run.ts';

/** Where files come from: the public repository and crates.io, or our mirror release. */
export type Origin = 'public' | 'mirror';

/** What to fetch and where to put it. */
export interface FetchRequest {
  readonly official: OfficialPin;
  readonly mirror: MirrorPin;
  readonly from: Origin;
  readonly folder: string;
  readonly download: Download;
  readonly log: (line: string) => void;
}

/** The branch that holds the official commit in the mirror's git bundle. */
export const BUNDLE_BRANCH = 'refs/heads/source';

const CACHE = join(homedir(), '.cache/vega');

/** The file names that hold instructions for an AI, wherever they are. They are no part of what is built. */
const INSTRUCTION_FILES = new Set(['agents.md', 'claude.md']);
/** The root folder that holds instructions for an AI. */
const INSTRUCTION_FOLDER = 'skills/';

/** The folder that every tool here reads the official source from. */
export function officialFolder(tree: string = readPins().official.tree): string {
  return join(CACHE, `rattle-official-${tree.slice(0, 12)}`);
}

/** The list of the files of a source folder, as `git ls-tree -r -z` gives it. */
function treeListFile(folder: string): string {
  return `${folder}.tree`;
}

/** The crates that came from the mirror with a source folder. */
function cratesFolder(folder: string): string {
  return `${folder}.crates`;
}

/** The arguments that have cargo take AnTT's crates from the mirror's copy. None if they came from crates.io. */
export function anttCargoArgs(folder: string = officialFolder()): string[] {
  const crates = cratesFolder(folder);
  if (!existsSync(crates)) return [];
  return ['--config', 'source.crates-io.replace-with="antt-crates"', '--config', `source.antt-crates.directory=${JSON.stringify(crates)}`];
}

/** Runs git on a repository without a working folder. It never asks for a password, so a repository that is gone is an error. */
export function bareGit(repository: string, args: readonly string[], input?: string): Buffer {
  return run('git', [`--git-dir=${repository}`, ...args], { env: { ...process.env, GIT_TERMINAL_PROMPT: '0' }, ...(input !== undefined && { input }) });
}

/** Makes a new bare repository. */
export function initBare(repository: string): void {
  run('git', ['init', '--quiet', '--bare', repository]);
}

/** Fetches the pinned commit of the public repository into a bare repository. */
export function fetchCommit(official: OfficialPin, repository: string): void {
  bareGit(repository, ['fetch', '--quiet', '--depth', '1', official.repository, official.commit]);
}

/** Throws unless the commit that was just fetched is the pinned one, with the pinned tree. */
export function requirePinned(official: OfficialPin, repository: string): void {
  const [commit, tree] = bareGit(repository, ['rev-parse', 'FETCH_HEAD^{commit}', 'FETCH_HEAD^{tree}']).toString().trim().split('\n');
  if (commit !== official.commit || tree !== official.tree) {
    throw new Error(`fetched commit ${commit} with tree ${tree}, but pins.json has commit ${official.commit} with tree ${official.tree}`);
  }
}

/** Downloads one file of the mirror and throws unless it is the pinned one. Gives its path. */
function fetchMirrorFile(request: FetchRequest, key: 'bundle' | 'crates', folder: string): string {
  const { mirror, download } = request;
  const file = mirror[key];
  if (file === null) throw new Error(`pins.json has no "${key}" of the mirror yet. Run: node chain/mirror.ts`);
  return downloadPinned(download, mirror, file, folder);
}

function isInstruction(path: string): boolean {
  return INSTRUCTION_FILES.has(basename(path).toLowerCase()) || path.startsWith(INSTRUCTION_FOLDER);
}

/** Writes the files of the fetched commit, without the instructions for an AI, and beside them the list of all its files. */
function writeSource(repository: string, folder: string): void {
  const list = bareGit(repository, ['ls-tree', '-r', '-z', 'FETCH_HEAD']);
  const files = parseTreeList(list).filter((file) => !isInstruction(file.path));
  const contents = bareGit(repository, ['cat-file', '--batch'], files.map((file) => `${file.id}\n`).join(''));
  const partial = `${folder}.partial-${process.pid}`;
  try {
    let at = 0;
    for (const file of files) {
      // Each object is a line with its id, its type and its size, then its bytes, then a line end.
      const start = contents.indexOf('\n', at) + 1;
      const end = start + Number(contents.toString('latin1', at, start - 1).split(' ')[2]);
      writeTreeFile(join(partial, file.path), file, contents.subarray(start, end));
      at = end + 1;
    }
    rmSync(treeListFile(folder), { force: true });
    writeFileSync(treeListFile(folder), list, { mode: 0o444 });
    renameSync(partial, folder);
  } finally {
    rmSync(partial, { recursive: true, force: true });
  }
}

function writeTreeFile(path: string, file: TreeFile, bytes: Buffer): void {
  mkdirSync(dirname(path), { recursive: true });
  if (file.mode === '120000') symlinkSync(bytes, path);
  else writeFileSync(path, bytes, { mode: file.mode === '100755' ? 0o555 : 0o444, flag: 'wx' });
}

/** Throws unless a source folder has exactly the pinned files. The list beside it is checked too: its tree id is the pinned one. */
function checkSource(official: OfficialPin, folder: string): number {
  const listFile = treeListFile(folder);
  if (!existsSync(listFile)) throw new Error(`${listFile} is missing, so ${folder} cannot be checked. Remove the folder and run this again`);
  const files = parseTreeList(readFileSync(listFile));
  const tree = treeId(files);
  if (tree !== official.tree) throw new Error(`${listFile} lists tree ${tree}, but pins.json has ${official.tree}. Remove it and ${folder}, and run this again`);
  const wanted = new Map(files.filter((file) => !isInstruction(file.path)).map((file) => [file.path, `${file.mode} ${file.id}`]));
  requireSame(folder, wanted, describeFolder(folder, describeAsGit));
  return wanted.size;
}

/** Gets the source unless it is there, and checks it. Gives where the crates should come from and the number of downloads. */
function fetchSource(request: FetchRequest): { readonly origin: Origin; readonly downloads: number } {
  const { official, folder, log } = request;
  let origin = request.from;
  let downloads = 0;
  if (!isFilled(folder)) {
    const work = mkdtempSync(join(tmpdir(), 'vega-fetch-'));
    try {
      const repository = join(work, 'source.git');
      initBare(repository);
      if (origin === 'public') {
        const failure = failureOf(() => fetchCommit(official, repository));
        if (failure !== undefined) {
          log(`the public repository did not give the commit, so the mirror is used. Reason: ${failure}`);
          origin = 'mirror';
        }
      }
      if (origin === 'mirror') {
        const bundle = fetchMirrorFile(request, 'bundle', work);
        bareGit(repository, ['fetch', '--quiet', bundle, BUNDLE_BRANCH]);
      }
      requirePinned(official, repository);
      mkdirSync(dirname(folder), { recursive: true });
      writeSource(repository, folder);
      downloads = 1;
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
  }
  const count = checkSource(official, folder);
  sealFolders(folder);
  log(`source: ${count} files are right in ${folder}`);
  return { origin, downloads };
}

/** Runs an action that may fail for a reason outside this computer. Gives the reason if it did. */
function failureOf(action: () => void): string | undefined {
  try {
    action();
    return undefined;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

/** Unpacks the crates of the mirror beside the source. */
function unpackMirrorCrates(request: FetchRequest): void {
  const work = mkdtempSync(join(tmpdir(), 'vega-crates-'));
  const target = cratesFolder(request.folder);
  const partial = `${target}.partial-${process.pid}`;
  try {
    const archive = fetchMirrorFile(request, 'crates', work);
    mkdirSync(partial);
    run('tar', ['-xzf', archive, '-C', partial]);
    renameSync(partial, target);
  } finally {
    rmSync(work, { recursive: true, force: true });
    rmSync(partial, { recursive: true, force: true });
  }
}

/** Gets the crates unless they are there, and checks them. Gives the number of downloads. */
function fetchCrates(request: FetchRequest, origin: Origin): number {
  const { folder, log } = request;
  const fetchAll = ['fetch', '--quiet', '--locked', '--manifest-path', join(folder, 'antt/Cargo.toml')];
  let downloads = 0;
  if (!existsSync(cratesFolder(folder))) {
    if (origin === 'public') {
      const crates = lockedCrates(folder);
      const absent = crates.filter((crate) => cachedCrate(crate) === undefined);
      const isComplete = failureOf(() => nightlyCargo([...fetchAll, '--offline'])) === undefined;
      const failure = isComplete ? undefined : failureOf(() => nightlyCargo(fetchAll));
      if (failure === undefined) {
        checkCached(crates);
        for (const crate of absent) log(`downloaded ${crate.name} ${crate.version}`);
        log(`crates: ${crates.length} are right in cargo's cache`);
        return absent.length;
      }
      log(`cargo did not get the crates, so the mirror is used. Reason: ${failure}`);
    }
    unpackMirrorCrates(request);
    downloads = 1;
  }
  const count = checkVendored(cratesFolder(folder), folder);
  sealFolders(cratesFolder(folder));
  nightlyCargo([...fetchAll, '--offline', ...anttCargoArgs(folder)]);
  log(`crates: ${count} are right in ${cratesFolder(folder)}`);
  return downloads;
}

/** Gets what is not there yet and checks all of it. Gives the number of downloads. */
export function fetchOfficial(request: FetchRequest): number {
  // Without this, a toolchain that is not installed would look like crates that crates.io does not give.
  nightlyCargo(['--version']);
  const { origin, downloads } = fetchSource(request);
  return downloads + fetchCrates(request, origin);
}

function isOrigin(text: string): text is Origin {
  return text === 'public' || text === 'mirror';
}

if (import.meta.main) {
  const { values } = parseArgs({ options: { from: { type: 'string', default: 'public' }, into: { type: 'string' } } });
  if (!isOrigin(values.from)) throw new Error(`--from must be public or mirror: ${values.from}`);
  const { official, mirror } = readPins();
  const folder = values.into === undefined ? officialFolder(official.tree) : resolve(values.into);
  const downloads = fetchOfficial({ official, mirror, from: values.from, folder, download: downloadRelease, log: console.log });
  console.log(`${downloads} downloads`);
  console.log(`tree ${official.tree}`);
}
