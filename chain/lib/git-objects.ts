/* The ids that git gives to files and trees, computed here so that a folder is checked without a repository. */
import { createHash } from 'node:crypto';
import type { FileKind } from './folder.ts';

/** One line of `git ls-tree -r`. */
export interface TreeFile {
  readonly mode: string;
  readonly id: string;
  readonly path: string;
}

const MODE_OF_KIND: Readonly<Record<FileKind, string>> = { file: '100644', executable: '100755', link: '120000' };
const FOLDER_MODE = '40000';

function objectId(type: 'blob' | 'tree', bytes: Buffer): string {
  return createHash('sha1').update(`${type} ${bytes.length}\0`).update(bytes).digest('hex');
}

/** The mode and the blob id of a file, as `git ls-tree` shows them. */
export function describeAsGit(kind: FileKind, bytes: Buffer): string {
  return `${MODE_OF_KIND[kind]} ${objectId('blob', bytes)}`;
}

/** Reads the output of `git ls-tree -r -z`. Throws for an entry that is not a file or a link. */
export function parseTreeList(list: Buffer): TreeFile[] {
  return list
    .toString()
    .split('\0')
    .filter((line) => line !== '')
    .map((line) => {
      const match = /^(100644|100755|120000) blob ([0-9a-f]{40})\t(.+)$/s.exec(line);
      const [, mode, id, path] = match ?? [];
      if (mode === undefined || id === undefined || path === undefined) throw new Error(`the tree has an entry that is not a file or a link: ${line}`);
      return { mode, id, path };
    });
}

/** The id of the tree that has these files. It equals the pinned id only if the whole list is right. */
export function treeId(files: readonly TreeFile[]): string {
  const folders = new Map<string, TreeFile[]>();
  const entries: { readonly sortKey: Buffer; readonly bytes: Buffer }[] = [];
  const add = (mode: string, name: string, id: string): void => {
    // Git sorts a folder as if its name ended with a slash.
    const sortKey = Buffer.from(mode === FOLDER_MODE ? `${name}/` : name);
    entries.push({ sortKey, bytes: Buffer.concat([Buffer.from(`${mode} ${name}\0`), Buffer.from(id, 'hex')]) });
  };
  for (const { mode, id, path } of files) {
    const slash = path.indexOf('/');
    if (slash === -1) {
      add(mode, path, id);
      continue;
    }
    const name = path.slice(0, slash);
    const inside = folders.get(name) ?? [];
    inside.push({ mode, id, path: path.slice(slash + 1) });
    folders.set(name, inside);
  }
  for (const [name, inside] of folders) add(FOLDER_MODE, name, treeId(inside));
  entries.sort((a, b) => Buffer.compare(a.sortKey, b.sortKey));
  return objectId('tree', Buffer.concat(entries.map((entry) => entry.bytes)));
}
