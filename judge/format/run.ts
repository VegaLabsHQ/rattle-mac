/* The layout of the Rust code, and what clippy says of it.
 * usage: node judge/format/run.ts */
import type { Counts } from '../lib/result.ts';
import { isInput, repositoryFiles } from '../lib/items.ts';
import { REPOSITORY, runSteps, runStep } from '../lib/steps.ts';

async function cargo(args: readonly string[]): Promise<Counts> {
  await runStep('cargo', args);
  return { files: repositoryFiles(REPOSITORY).filter((file) => file.endsWith('.rs') && isInput(['translate/', 'vrc/'], file)).length };
}

await runSteps([
  { name: 'format', check: () => cargo(['fmt', '--all', '--check']) },
  { name: 'clippy', check: () => cargo(['clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings']) },
]);
