/* Checks that ORIGINS.md names every file that came from outside, and that the first commit has each one unchanged. It also has to
 * give a reason for each official file that a patch of the compiler changes.
 * usage: node chain/origins.ts --check */
import { readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { parseArgs } from 'node:util';
import { differences } from './lib/folder.ts';
import { runText } from './lib/run.ts';
import { compilerPatches } from './patched.ts';

const REPOSITORY = join(import.meta.dirname, '..');
const ORIGINS_FILE = join(REPOSITORY, 'ORIGINS.md');
const FULL_ID = /^[0-9a-f]{40}$/;
const LICENSES = new Set(['Apache-2.0']);
/** As is, modified, draft. */
const VERDICTS = new Set(['\u{ADF8}\u{B300}\u{B85C}', '\u{ACE0}\u{CCD0}\u{C11C}', '\u{CD08}\u{C548}']);
const COLUMNS = 7;
/** The heading of the table and the line below it. */
const HEADING_ROWS = 2;

/** Reads the table: the blob id of each file, by its path in the first commit. */
function readTable(text: string): Map<string, string> {
  const rows = text.split('\n').filter((line) => line.startsWith('|')).slice(HEADING_ROWS);
  const blobs = new Map<string, string>();
  for (const row of rows) {
    const cells = row.split('|').slice(1, -1).map((cell) => cell.trim().replaceAll('`', ''));
    const [path = '', repository = '', commit = '', source = '', blob = '', license = '', verdict = ''] = cells;
    const isRight =
      cells.length === COLUMNS && path !== '' && repository !== '' && source !== '' && FULL_ID.test(commit) && FULL_ID.test(blob) && LICENSES.has(license) && VERDICTS.has(verdict);
    if (!isRight) throw new Error(`ORIGINS.md has a row without a full commit id, a full blob id, a known license or a known verdict:\n${row}`);
    if (blobs.has(path)) throw new Error(`ORIGINS.md names ${path} twice`);
    blobs.set(path, blob);
  }
  return blobs;
}

/** The blob id of each file of the first commit, by its path. */
function readFirstCommit(): Map<string, string> {
  const first = runText('git', ['-C', REPOSITORY, 'rev-list', '--max-parents=0', 'HEAD']);
  const lines = runText('git', ['-C', REPOSITORY, 'ls-tree', '-r', '--format=%(path)%x09%(objectname)', first]).split('\n');
  return new Map(
    lines.map((line) => {
      const [path = '', blob = ''] = line.split('\t');
      return [path, blob];
    }),
  );
}

/** The official files that have a reason below the heading of each patch in ORIGINS.md, as `PATCH: FILE`. */
function readReasons(text: string): string[] {
  const reasons: string[] = [];
  let patch = '';
  for (const line of text.split('\n')) {
    patch = /^### `(.+\.patch)`$/.exec(line)?.[1] ?? patch;
    const file = /^- `(rattle\/[^`]+)`: \S/.exec(line)?.[1];
    if (file !== undefined) reasons.push(`${patch}: ${file}`);
  }
  return reasons;
}

/** The official files that patches change, in the same form. The patches are given by their names. */
function readChanges(patches: Readonly<Record<string, string>>): string[] {
  return Object.entries(patches).flatMap(([patch, text]) => [...text.matchAll(/^diff --git a\/(\S+) b\/\1$/gm)].map((match) => `${patch}: ${match[1]}`));
}

/** What a list has that another lacks, or has twice. */
function surplus(list: readonly string[], other: readonly string[]): string[] {
  return list.filter((item, index) => !other.includes(item) || list.indexOf(item) !== index);
}

/** Throws unless ORIGINS.md has one reason for each official file that a patch changes, and no other. Gives how many those are. */
export function checkReasons(text: string, patches: Readonly<Record<string, string>>): number {
  const [reasons, changes] = [readReasons(text), readChanges(patches)];
  const wrong = [...surplus(changes, reasons).map((change) => `no reason: ${change}`), ...surplus(reasons, changes).map((reason) => `no such change, or twice: ${reason}`)];
  if (wrong.length > 0) throw new Error(`ORIGINS.md does not have one reason for each file that a patch changes:\n${wrong.join('\n')}`);
  return changes.length;
}

if (import.meta.main) {
  const { values } = parseArgs({ options: { check: { type: 'boolean', default: false } } });
  if (!values.check) throw new Error('usage: node chain/origins.ts --check');
  const text = readFileSync(ORIGINS_FILE, 'utf8');
  const table = readTable(text);
  const problems = differences(table, readFirstCommit());
  if (problems !== '') throw new Error(`the first commit does not have the files of ORIGINS.md:\n${problems}`);
  console.log(`${table.size} files of ORIGINS.md are the same in the first commit`);
  const patches = Object.fromEntries(compilerPatches().map((file) => [basename(file), readFileSync(file, 'utf8')]));
  console.log(`${checkReasons(text, patches)} changes of official files have a reason`);
}
