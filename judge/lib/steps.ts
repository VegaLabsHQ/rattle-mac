/* What the programs of the items share: running their steps, counting tests, and giving the result. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { join } from 'node:path';
import { type Counts, failure, giveOutcome } from './result.ts';

/** The folder of this repository. */
export const REPOSITORY: string = join(import.meta.dirname, '../..');

/** One part of what an item checks. */
export interface Step {
  readonly name: string;
  /** Gives how much it checked. Throws if something is wrong. */
  readonly check: () => Counts | Promise<Counts>;
}

/** Runs a program in the repository, passes on what it writes as it comes, and gives its standard output. Throws if it fails. */
export async function runStep(command: string, args: readonly string[]): Promise<string> {
  const child = spawn(command, args, { cwd: REPOSITORY, stdio: ['ignore', 'pipe', 'inherit'] });
  const parts: Buffer[] = [];
  child.stdout.on('data', (part: Buffer) => {
    process.stdout.write(part);
    parts.push(part);
  });
  const [status]: unknown[] = await once(child, 'close');
  if (status !== 0) throw new Error(`${[command, ...args].join(' ')} failed`);
  return Buffer.concat(parts).toString();
}

/** Counts of tests. No test at all means that a name has changed, and none of what should be tested was. */
function testCounts(passed: number, skipped: number): Counts {
  if (!(passed > 0)) throw new Error('no test ran');
  return skipped > 0 ? { passed, skipped } : { passed };
}

/** Reads how many tests `cargo test` ran, from the line that it writes for each program of tests. */
export function readCargoCounts(output: string): Counts {
  let [passed, ignored] = [0, 0];
  for (const line of output.matchAll(/^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored;/gm)) {
    passed += Number(line[1]);
    ignored += Number(line[2]);
  }
  return testCounts(passed, ignored);
}

/** Reads how many tests `node --test` ran, from the end of its report. */
export function readNodeCounts(output: string): Counts {
  const count = (name: string): number => Number(output.match(new RegExp(`^\u{2139} ${name} (\\d+)$`, 'gmu'))?.at(-1)?.split(' ').at(-1));
  return testCounts(count('pass'), count('skipped') + count('todo'));
}

/** Runs `cargo test` with some arguments. */
export async function cargoTest(args: readonly string[]): Promise<Counts> {
  return readCargoCounts(await runStep('cargo', ['test', '--locked', ...args]));
}

/** Runs `node --test` with some arguments, of which the last are files. */
export async function nodeTest(args: readonly string[]): Promise<Counts> {
  return readNodeCounts(await runStep(process.execPath, ['--test', '--test-reporter=spec', ...args]));
}

/** Runs all steps of an item, also after one has failed, and gives the result of this process. */
export async function runSteps(steps: readonly Step[]): Promise<void> {
  const counts: Record<string, number> = {};
  const problems: string[] = [];
  for (const { name, check } of steps) {
    try {
      for (const [what, count] of Object.entries(await check())) counts[`${name} ${what}`] = count;
    } catch (error) {
      if (!(error instanceof Error)) throw error;
      console.error(error);
      problems.push(`${name}: ${error.message}`);
    }
  }
  giveOutcome(problems.length === 0 ? { result: 'pass', counts } : { ...failure(problems.join('. ')), counts });
}
