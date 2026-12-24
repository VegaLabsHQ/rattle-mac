/* Finds which functions of macOS a program needs, and whether Apple has published them. Others may change or go away with any update, and
 * Apple refuses programs that have them in its store. */
import { globSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run, runText } from '../../chain/lib/run.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';

/** Headers for code inside the kernel. They have the names of system calls that no program may use. */
const FOR_THE_KERNEL = 'Kernel.framework';

/** Where the headers are that Apple publishes, in the folder of the SDK. The other folders there are links to these. */
const HEADERS = [
  'usr/include/**/*.h',
  'System/Library/Frameworks/*.framework/Versions/*/Headers/**/*.h',
  'System/Library/Frameworks/*.framework/Versions/*/Frameworks/*.framework/Versions/*/Headers/**/*.h',
];

/** The names in C of all that a program or an object takes from libraries. */
export function importedNames(program: string): string[] {
  const symbols = runText(join(appleTools().bin, 'nm'), ['-u', '-j', program]).split('\n').filter((line) => line !== '');
  // A symbol has a `_` before the name, and may have a variant after it, as in `_fopen$DARWIN_EXTSN`.
  return [...new Set(symbols.map((symbol) => symbol.replace(/^_/, '').replace(/\$.*$/, '')))];
}

/** Which of these names are in no header of the SDK for programs. A name in a comment doesn't count. */
function undeclaredNames(names: readonly string[]): string[] {
  const { sdk } = appleTools();
  const missing = new Set(names);
  const files = globSync(HEADERS, { cwd: sdk }).filter((file) => !file.includes(FOR_THE_KERNEL));
  if (files.length === 0) throw new Error(`${sdk} has no headers`);
  for (const file of files) {
    if (missing.size === 0) break;
    const text = readFileSync(join(sdk, file), 'latin1').replaceAll(/\/\*[^]*?\*\/|\/\/.*/g, ' ');
    for (const [word] of text.matchAll(/\w+/g)) missing.delete(word);
  }
  return [...missing];
}

/** The names of what clang itself calls for plain C, as the object of `support.c` has them. */
function namesOfClang(): string[] {
  const { clang, sdk } = appleTools();
  const folder = mkdtempSync(join(tmpdir(), 'vega-support-'));
  try {
    const object = join(folder, 'support.o');
    run(clang, ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-O2', '-Wall', '-Wextra', '-Werror', '-c', join(import.meta.dirname, 'support.c'), '-o', object]);
    return importedNames(object);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Which of these names Apple has not published: no header has them, and its clang doesn't need them for plain C either. */
export function privateNames(names: readonly string[]): string[] {
  const ofClang = new Set(namesOfClang());
  return undeclaredNames(names.filter((name) => !ofClang.has(name)));
}
