/* Finds the functions of macOS that the runtime calls. An export of a program can't have one of these names, since the runtime would
 * call that one. `translate` has them in `src/c/needs.txt`, and a test of the runtime compares that with what this finds.
 * usage: node runtime/needs.ts   writes that file */
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { compileRuntime } from '../chain/lib/clang.ts';
import { runText } from '../chain/lib/run.ts';
import { appleTools, ensurePinnedApple } from '../pins/apple.ts';

/** The list that `translate` reads. */
export const NEEDS_FILE: string = join(import.meta.dirname, '../translate/src/c/needs.txt');

/** The files that every program gets. */
export const SOURCES: readonly string[] = readdirSync(import.meta.dirname).filter((file) => file.endsWith('.c')).toSorted().map((file) => join(import.meta.dirname, file));

/** The names that some objects take from elsewhere, without what follows a `$`: a header may ask for one version of a function, as in
 * `realpath$DARWIN_EXTSN`. */
export function namesFromElsewhere(objects: readonly string[]): string[] {
  const [wanted, defined] = [new Set<string>(), new Set<string>()];
  for (const object of objects) {
    for (const line of runText(join(appleTools().bin, 'nm'), ['-g', object]).split('\n')) {
      const [, kind, name] = /([A-Z]) _([^\s$]+)\S*$/.exec(line) ?? [];
      if (name !== undefined) (kind === 'U' ? wanted : defined).add(name);
    }
  }
  return [...wanted].filter((name) => !defined.has(name)).toSorted();
}

/** Gives the text that the file has to have. */
export async function findNeeds(): Promise<string> {
  const work = mkdtempSync(join(tmpdir(), 'vega-runtime-needs-'));
  try {
    const { objects } = await compileRuntime(join(work, 'objects'));
    // The program has this one.
    return namesFromElsewhere(objects).filter((name) => name !== 'rattle_main').map((name) => `${name}\n`).join('');
  } finally {
    rmSync(work, { recursive: true });
  }
}

if (import.meta.main) {
  ensurePinnedApple();
  writeFileSync(NEEDS_FILE, await findNeeds());
}
