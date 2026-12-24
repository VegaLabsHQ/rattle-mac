/* The tests of this repository's own code: of the Rust crates, of the scripts, and of the runtime.
 * usage: node judge/units/run.ts --runtime plain|all
 * With `plain`, the runtime's tests run in the build that a release has, without those of the two sanitizers. */
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { isInput, readItems, repositoryFiles } from '../lib/items.ts';
import { cargoTest, nodeTest, REPOSITORY, runSteps } from '../lib/steps.ts';

const RUNTIME_TEST = 'runtime/test.ts';
/** The names of the tests to run in `runtime/test.ts`. */
const RUNTIME_ARGUMENTS = new Map([
  ['plain', ['--test-name-pattern=^plain$', '--test-name-pattern=^names$']],
  ['all', []],
]);
/** How many files with tests run at once. */
const FILES_AT_ONCE = 4;

/** All files with tests of the scripts. A test in a folder that isn't an input of this item would keep an old result when it changes. */
function scriptTests(): string[] {
  const files = repositoryFiles(REPOSITORY).filter((file) => file.endsWith('.test.ts'));
  const inputs = readItems(REPOSITORY).find(({ id }) => id === 'units')?.inputs ?? [];
  const missing = files.filter((file) => !isInput(inputs, file));
  if (missing.length > 0) throw new Error(`the inputs in judge/units/item.json must have the folders of these tests: ${missing.join(', ')}`);
  return files;
}

const { values } = parseArgs({ options: { runtime: { type: 'string', default: 'all' } } });
const runtimeArguments = RUNTIME_ARGUMENTS.get(values.runtime);
if (runtimeArguments === undefined) throw new Error('usage: node judge/units/run.ts --runtime plain|all');
await runSteps([
  { name: 'rust', check: () => cargoTest(['--workspace', '--manifest-path', join(REPOSITORY, 'Cargo.toml')]) },
  { name: 'scripts', check: () => nodeTest([`--test-concurrency=${FILES_AT_ONCE}`, ...scriptTests()]) },
  { name: 'runtime', check: () => nodeTest([...runtimeArguments, RUNTIME_TEST]) },
]);
