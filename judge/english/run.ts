/* Whether all text in code is English: no file but a document has a letter of Hangul, in its name or in its text.
 * usage: node judge/english/run.ts */
import { lstatSync, readFileSync, readlinkSync } from 'node:fs';
import { join } from 'node:path';
import { repositoryFiles } from '../lib/items.ts';
import { hangulLines } from '../lib/english.ts';
import { REPOSITORY, runSteps } from '../lib/steps.ts';

await runSteps([
  {
    name: 'code',
    check: () => {
      const files = repositoryFiles(REPOSITORY).filter((file) => !file.endsWith('.md'));
      const found = files.flatMap((file) => {
        const path = join(REPOSITORY, file);
        const text = lstatSync(path).isSymbolicLink() ? Buffer.from(readlinkSync(path)) : readFileSync(path);
        return hangulLines(file, text);
      });
      for (const line of found) console.log(line);
      if (found.length > 0) throw new Error(`${found.length} lines have Hangul. Write them in English, or a letter that a test needs as \\u{AC00}`);
      return { files: files.length };
    },
  },
]);
