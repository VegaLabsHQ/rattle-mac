/* Checks the proofs: `vrc prove` with the real compiler, or the proof checker AnTT by its own tests.
 * usage: node judge/proof/run.ts [library] [cat] [refuse] [foreign] [edit]
 *        node judge/proof/run.ts antt
 * Without a name it runs the first five. `antt` takes more than an hour, so it is an item of its own (`judge/proof-antt`). `vrc prove`
 * takes the lock of heavy work itself for each theorem, and `antt` for its build, so this must not have it. */
import { join } from 'node:path';
import { REPOSITORY, runSteps } from '../lib/steps.ts';
import { testAntt } from './antt.ts';

const asked = process.argv.slice(2);
if (asked.length === 1 && asked[0] === 'antt') {
  await runSteps([{ name: 'antt', check: () => testAntt(join(REPOSITORY, 'build/proof/antt')) }]);
} else {
  // This builds `vrc` when it is read, which the tests of AnTT have no use for.
  const { PARTS } = await import('./prove.ts');
  const names = asked.length === 0 ? [...PARTS.keys()] : asked;
  await runSteps(
    names.map((name) => {
      const check = PARTS.get(name);
      if (check === undefined) throw new Error(`usage: node judge/proof/run.ts ${[...PARTS.keys()].map((it) => `[${it}]`).join(' ')} | antt`);
      return { name, check };
    }),
  );
}
