/* Compares every file of a folder with a list of what the folder must hold, and names each file that differs. It also makes copies
 * of sources that can be changed, and applies our patches to them. */
import { chmodSync, existsSync, lstatSync, readdirSync, readFileSync, readlinkSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { run } from './run.ts';

/** What a path is. The bytes of a link are its target. */
export type FileKind = 'file' | 'executable' | 'link';

/** Describes one file by its kind and its bytes. Two files are the same when their descriptions are. */
export type Describe = (kind: FileKind, bytes: Buffer) => string;

/** How many differing files an error names. The rest are counted. */
const NAMED_DIFFERENCES = 20;

const EXECUTABLE_BIT = 0o100;

/** Whether a folder is there and holds something. */
export function isFilled(folder: string): boolean {
  return existsSync(folder) && readdirSync(folder).length > 0;
}

/** Describes every file below a folder, by its path from there. */
export function describeFolder(folder: string, describe: Describe): Map<string, string> {
  const files = new Map<string, string>();
  const walk = (from: string): void => {
    for (const entry of readdirSync(join(folder, from), { withFileTypes: true })) {
      const path = join(from, entry.name);
      const full = join(folder, path);
      if (entry.isDirectory()) walk(path);
      else if (entry.isSymbolicLink()) files.set(path, describe('link', readlinkSync(full, { encoding: 'buffer' })));
      else if (entry.isFile()) {
        const kind = (lstatSync(full).mode & EXECUTABLE_BIT) === 0 ? 'file' : 'executable';
        files.set(path, describe(kind, readFileSync(full)));
      } else throw new Error(`${full} is not a file, a folder or a link`);
    }
  };
  walk('');
  return files;
}

/** Names the files that a list has and a place lacks, or the other way around, or that differ. Empty if there are none. */
export function differences(listed: ReadonlyMap<string, string>, found: ReadonlyMap<string, string>): string {
  const lines: string[] = [];
  for (const [path, wanted] of listed) {
    const actual = found.get(path);
    if (actual === undefined) lines.push(`missing: ${path}`);
    else if (actual !== wanted) lines.push(`changed: ${path}`);
  }
  for (const path of found.keys()) if (!listed.has(path)) lines.push(`not in the list: ${path}`);
  const rest = lines.length - NAMED_DIFFERENCES;
  return [...lines.slice(0, NAMED_DIFFERENCES), ...(rest > 0 ? [`and ${rest} more`] : [])].join('\n');
}

/** Throws unless a folder holds exactly the listed files. The error names the files that differ. */
export function requireSame(folder: string, listed: ReadonlyMap<string, string>, found: ReadonlyMap<string, string>): void {
  const problems = differences(listed, found);
  if (problems === '') return;
  throw new Error(`${folder} does not hold the pinned files:\n${problems}\nRemove it and run this again: chmod -R u+w '${folder}' && rm -r '${folder}'`);
}

/** Copies a folder of read-only files to a new place, where they can be changed. On APFS the copy takes no space. */
export function cloneFolder(from: string, to: string): void {
  run('cp', ['-c', '-R', from, to]);
  run('chmod', ['-R', 'u+w', to]);
}

/** Applies a patch to the files of a folder. Its paths start there. */
export function applyPatch(folder: string, patch: string): void {
  // In a repository, git would take the paths from the top of that, and pass over all that aren't in this folder without a word.
  const env = { ...process.env, GIT_CEILING_DIRECTORIES: dirname(resolve(folder)) };
  run('git', ['-C', folder, 'apply', resolve(patch)], { env });
}

/** Makes every folder from here down read-only, so that no program leaves a file of its own there. */
export function sealFolders(folder: string): void {
  for (const entry of readdirSync(folder, { withFileTypes: true })) if (entry.isDirectory()) sealFolders(join(folder, entry.name));
  chmodSync(folder, 0o555);
}
