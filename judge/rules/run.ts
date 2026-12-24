/* Rules of this repository that a program can check: the IR has no promise to LLVM that the official semantics don't allow, each
 * file from outside is in ORIGINS.md with the blob id that the first commit has, and no defect is closed without its reason.
 * usage: node judge/rules/run.ts */
import type { Counts } from '../lib/result.ts';
import { cargoTest, REPOSITORY, runSteps, runStep } from '../lib/steps.ts';
import { readLedger } from '../lib/ledger.ts';

/** The test that looks for such promises in the IR of all operations. */
const PROMISES_TEST = ['--package', 'translate', '--test', 'emitted', '--', '--exact', 'forbidden_facts'];

async function checkOrigins(): Promise<Counts> {
  const output = await runStep(process.execPath, ['chain/origins.ts', '--check']);
  return { files: Number(/^(\d+) files/m.exec(output)?.[1]) };
}

await runSteps([
  { name: 'promises', check: () => cargoTest(PROMISES_TEST) },
  { name: 'origins', check: checkOrigins },
  { name: 'ledger', check: () => ({ defects: readLedger(REPOSITORY).length }) },
]);
