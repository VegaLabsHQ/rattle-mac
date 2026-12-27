/* The compiler with our patches, which every program is built with: it builds itself, the patches have changed nothing that they
 * can't reach, it compiles the official source as the official compiler does, and the patches do what they are for.
 * usage: node judge/patched/run.ts [--jobs COUNT]
 * This leaves the compiler in the toolchain of this worktree. */
import { parseArgs } from 'node:util';
import { requireAntt } from '../../chain/antt.ts';
import { DEVELOPMENT_TOOLCHAIN, toolchainIn } from '../../chain/toolchain.ts';
import type { Counts } from '../lib/result.ts';
import { nodeTest, runStep, runSteps } from '../lib/steps.ts';
import { buildToolchain } from '../lib/toolchain.ts';

const { values } = parseArgs({ options: { jobs: { type: 'string' } } });
const jobs = values.jobs === undefined ? [] : ['--jobs', values.jobs];

async function build(): Promise<Counts> {
  requireAntt();
  const output = await buildToolchain(['--compare', ...jobs]);
  return { crates: Number(/^(\d+) crates that no patch reaches/m.exec(output)?.[1]) };
}

async function reproduce(): Promise<Counts> {
  const { rattle } = toolchainIn(DEVELOPMENT_TOOLCHAIN);
  const output = await runStep(process.execPath, ['chain/reproduce.ts', '--compiler', rattle, '--other-compiler-line', ...jobs]);
  return { files: Number(/^stage2 \d+\/\d+, stage5 (\d+)\/\d+$/m.exec(output)?.[1]) };
}

/** The other tests are skipped where there is no such toolchain, but here there is one. */
async function behave(): Promise<Counts> {
  const counts = await nodeTest(['chain/test/patched.test.ts', 'chain/test/references.test.ts']);
  if (counts['skipped'] !== undefined) throw new Error(`${counts['skipped']} tests were skipped`);
  return counts;
}

await runSteps([
  { name: 'build', check: build },
  { name: 'reproduce', check: reproduce },
  { name: 'tests', check: behave },
]);
