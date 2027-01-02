/* Keeps our own copy of Apple's clang, linker and macOS SDK, so that an Xcode update changes no build of ours.
 * usage: node pins/apple.ts
 * It makes the copy from the installed Xcode if there is none, and otherwise only checks each file against the pinned
 * list. These are Apple's files: they stay on this computer, and never go into the repository or a release. */
import { existsSync, lstatSync, mkdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { type Describe, describeFolder, requireSame, sealFolders } from '../chain/lib/folder.ts';
import { run, runText } from '../chain/lib/run.ts';
import { sha256 } from '../chain/lib/sha256.ts';
import { type ApplePin, readPins, type ToolPins, writePin } from './pins.ts';

/** The programs that builds use, and those that they look for beside themselves. */
const PROGRAMS = [
  'clang',
  'ld',
  'dsymutil',
  'ar',
  'ranlib', // ar runs it to write the table of an archive
  'nm',
  'otool',
  'otool-classic', // otool runs one of these two, depending on its arguments
  'llvm-objdump',
];
/** The libraries that `ld` loads from `../lib`. */
const LIBRARIES = ['libtapi', 'libcodedirectory', 'libLTO', 'libswiftDemangle'];
/** The list of the copied files, inside the copy. */
const LIST = 'files.txt';

/** The versions that decide what a build gives. */
export type AppleVersions = Pick<ToolPins, 'clang' | 'ld' | 'sdk'>;

/** An installed toolchain and SDK that a copy can be made from. */
export interface AppleSource {
  readonly toolchain: string;
  readonly sdk: string;
  readonly versions: AppleVersions;
}

/** A copy of files of Apple's to check or make. */
export interface CopyRequest {
  readonly folder: string;
  readonly pin: ApplePin | null;
  /** Writes the files to a new folder. It is called only if there is no copy. */
  readonly make: (folder: string) => void;
}

/** What to check or make. */
export interface AppleRequest {
  readonly folder: string;
  readonly versions: AppleVersions;
  readonly pin: ApplePin | null;
  /** Finds the installed tools. It is called only if there is no copy. */
  readonly findSource: () => AppleSource;
}

/** The paths inside a copy that a build uses. */
export interface AppleTools {
  readonly bin: string;
  readonly clang: string;
  readonly ld: string;
  readonly sdk: string;
}

/** Where the copy of the pinned clang is. */
export function appleFolder(clang: string = readPins().tools.clang): string {
  return join(homedir(), '.vega/toolchains', `apple-${clang}`);
}

/** The paths of the tools in a copy. */
export function appleTools(folder: string = appleFolder()): AppleTools {
  const bin = join(folder, 'tc/usr/bin');
  return { bin, clang: join(bin, 'clang'), ld: join(bin, 'ld'), sdk: join(folder, 'sdk') };
}

function versionIn(text: string, pattern: RegExp): string {
  const version = pattern.exec(text)?.[1];
  if (version === undefined) throw new Error(`no version in this output: ${text}`);
  return version;
}

/** Finds the toolchain and the SDK of the Xcode that is in use, with their versions. */
export function installedSource(): AppleSource {
  const clang = runText('xcrun', ['--find', 'clang']);
  const sdk = realpathSync(runText('xcrun', ['--sdk', 'macosx', '--show-sdk-path']));
  return {
    toolchain: join(dirname(clang), '../..'),
    sdk,
    versions: {
      clang: versionIn(runText(clang, ['--version']), /\((clang-[\d.]+)\)/),
      // The linker prints its version to standard error.
      ld: versionIn(runText('sh', ['-c', '"$0" -v 2>&1', join(dirname(clang), 'ld')]), /PROJECT:(ld-[\d.]+)/),
      sdk: runText('plutil', ['-extract', 'Version', 'raw', join(sdk, 'SDKSettings.plist')]),
    },
  };
}

const describeFile: Describe = (kind, bytes) => `${kind} ${sha256(bytes)}`;

/** Describes every file of a copy except the list itself, by its path. */
function describeCopy(folder: string): Map<string, string> {
  const files = describeFolder(folder, describeFile);
  files.delete(LIST);
  return files;
}

/** The list as a text: a line per file with its kind, its SHA-256 and its path, in the order of the paths. */
function listText(files: ReadonlyMap<string, string>): string {
  return [...files.keys()]
    .toSorted()
    .map((path) => `${files.get(path)} ${path}\n`)
    .join('');
}

function parseList(list: string): Map<string, string> {
  return new Map(
    list
      .split('\n')
      .filter((line) => line !== '')
      .map((line) => {
        const [kind = '', hash = '', ...path] = line.split(' ');
        return [path.join(' '), `${kind} ${hash}`];
      }),
  );
}

/** Copies a file, a link or a folder. On APFS the copy takes no space until one of the two changes. */
export function clone(from: string, to: string): void {
  mkdirSync(dirname(to), { recursive: true });
  run('cp', ['-c', '-R', from, to]);
}

/** Copies a program, and the program that it links to. */
function cloneProgram(from: string, to: string, name: string): void {
  const path = join(from, name);
  clone(path, join(to, name));
  if (lstatSync(path).isSymbolicLink()) cloneProgram(from, to, readlinkSync(path));
}

function makeCopy(source: AppleSource, folder: string): void {
  const toolchain = join(folder, 'tc');
  for (const name of PROGRAMS) cloneProgram(join(source.toolchain, 'usr/bin'), join(toolchain, 'usr/bin'), name);
  for (const name of LIBRARIES) clone(join(source.toolchain, `usr/lib/${name}.dylib`), join(toolchain, `usr/lib/${name}.dylib`));
  clone(join(source.toolchain, 'usr/lib/clang'), join(toolchain, 'usr/lib/clang'));
  clone(source.sdk, join(folder, 'sdk'));
}

/** Throws unless the installed tools have the pinned versions. */
function requireVersions(installed: AppleVersions, pinned: AppleVersions, folder: string): void {
  for (const tool of ['clang', 'ld', 'sdk'] as const) {
    if (installed[tool] !== pinned[tool]) {
      throw new Error(`this Mac has ${tool} ${installed[tool]}, but pins.json has ${pinned[tool]}, and there is no copy of it in ${folder}`);
    }
  }
}

/** Throws unless a copy has exactly the pinned files. Gives the pin that it has. */
function checkCopy(folder: string, pin: ApplePin | null): ApplePin {
  const list = readFileSync(join(folder, LIST), 'utf8');
  const listed = parseList(list);
  const actual: ApplePin = { files: listed.size, sha256: sha256(list) };
  if (pin !== null && actual.sha256 !== pin.sha256) {
    throw new Error(`${join(folder, LIST)} has SHA-256 ${actual.sha256}, but pins.json has ${pin.sha256}. This is another copy than the pinned one`);
  }
  requireSame(folder, listed, describeCopy(folder));
  return actual;
}

/** Makes a copy unless it is there, and checks every file. Gives its pin, and whether it was made now. */
export function ensureCopy({ folder, pin, make }: CopyRequest): { readonly pin: ApplePin; readonly isNew: boolean } {
  const isNew = !existsSync(folder);
  if (isNew) {
    const partial = `${folder}.partial-${process.pid}`;
    try {
      make(partial);
      writeFileSync(join(partial, LIST), listText(describeCopy(partial)), { mode: 0o444 });
      checkCopy(partial, pin);
      try {
        renameSync(partial, folder);
      } catch (error) {
        // Somebody else may have put theirs there meanwhile. That one is checked below, like any that was there before.
        if (!existsSync(folder)) throw error;
      }
    } finally {
      rmSync(partial, { recursive: true, force: true });
    }
    sealFolders(folder);
  }
  return { pin: checkCopy(folder, pin), isNew };
}

/** Does this for the tools and the SDK of macOS. */
export function ensureApple({ folder, versions, pin, findSource }: AppleRequest): { readonly pin: ApplePin; readonly isNew: boolean } {
  const make = (to: string): void => {
    const source = findSource();
    requireVersions(source.versions, versions, folder);
    makeCopy(source, to);
  };
  return ensureCopy({ folder, pin, make });
}

/** Makes the pinned copy unless it is there, and checks every file. */
export function ensurePinnedApple(): { readonly folder: string; readonly pin: ApplePin; readonly isNew: boolean } {
  const { tools, apple } = readPins();
  const folder = appleFolder(tools.clang);
  return { folder, ...ensureApple({ folder, versions: tools, pin: apple, findSource: installedSource }) };
}

if (import.meta.main) {
  const { apple } = readPins();
  const { folder, pin, isNew } = ensurePinnedApple();
  if (apple === null) writePin('apple', pin);
  console.log(`${isNew ? 'copied' : 'checked'} ${pin.files} files in ${folder}`);
  console.log(`list ${pin.sha256}`);
}
