/* Runs programs of AnTT's tests, one at a time, within limits of time and memory. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { waitForMemory } from '../../chain/lib/heavy.ts';
import { runText } from '../../chain/lib/run.ts';
import { type Ended, runProcess } from '../lib/process.ts';
import { lastLines } from '../lib/result.ts';
import { needCalm, readResults, type Results } from './antt-results.ts';

/** How many tests a program runs at once. Few take much memory, and some start an `antt` that takes 2.3 GB. */
const THREADS = 6;

/** The most memory of a program with all that it starts, and the most seconds that it may take. */
const LIMITS = { bytes: 5e9, seconds: 7200 };

/** How a program of tests ends if a test failed. */
const FAILED = 101;

/** How much is shown of a program that ended without a result. */
const SHOWN_LINES = 20;

/** Variables of a program, by their names. */
export type Variables = Readonly<Record<string, string>>;

/** A program of tests. */
export interface TestProgram {
  /** `PACKAGE:TARGET` */
  readonly name: string;
  readonly file: string;
  /** The folder of its package, in which cargo would run it */
  readonly folder: string;
}

/** What a program of tests has done. The names of its tests begin with its own. */
export interface Ran extends Results {
  /** How many tests ran once more */
  readonly retried: number;
  /** The most memory that it had */
  readonly bytes: number;
}

/** How a program ended, and what it wrote. */
interface Finished {
  readonly ended: Ended;
  readonly output: string;
  /** Throws, with the end of what the program wrote. */
  readonly fail: (why: string) => never;
}

/** One run of a program: `label` names its files and what is said of it, and `threads` is how many of its tests run at once. */
interface Run {
  readonly program: TestProgram;
  readonly label: string;
  readonly args: readonly string[];
  readonly threads: number;
  readonly env: Variables;
  readonly outputs: string;
  readonly limits: typeof LIMITS;
}

/** Runs a program to its end, unless it goes over the limit of memory: then it gives how much it had. */
async function runWithin({ program, label, args, threads, env, outputs, limits }: Run): Promise<Finished | number> {
  const file = join(outputs, label.replace(':', '-'));
  const [output, errors] = [`${file}.out`, `${file}.err`];
  const fail = (why: string): never => {
    throw new Error([`${label} ${why}. The end of what it wrote:`, ...lastLines(output, SHOWN_LINES), ...lastLines(errors, SHOWN_LINES)].join('\n  '));
  };
  await waitForMemory(limits.bytes);
  const variables = Object.entries({ ...env, CARGO_MANIFEST_DIR: program.folder, RUST_TEST_THREADS: String(threads) }).map(([name, value]) => `${name}=${value}`);
  const ended = await runProcess({ command: ['/usr/bin/env', ...variables, program.file, ...args], prefix: [], cwd: program.folder, ...limits, output, errors });
  if (ended.isOverLimit) fail(`took more than ${limits.seconds} s`);
  return ended.isOverMemory ? ended.groupBytes : { ended, output: readFileSync(output, 'utf8'), fail };
}

/** Whether a program of tests is one without Rust's harness, as its manifest says. */
function isPlain({ name, folder }: TestProgram): boolean {
  return readFileSync(join(folder, 'Cargo.toml'), 'utf8').includes(`name = "${name.split(':')[1]}"\nharness = false\n`);
}

/** The names of all tests of a program, ignored ones too, as it lists them. */
function listTests({ name, file, folder }: TestProgram, env: Variables): string[] {
  const lines = runText(file, ['--list', '--format', 'terse'], { env: { ...process.env, ...env, CARGO_MANIFEST_DIR: folder } }).split('\n');
  return lines.map((line) => {
    if (!line.endsWith(': test')) throw new Error(`${name} listed something that is not a test: ${line}`);
    return line.slice(0, -': test'.length);
  });
}

/** Runs a program of tests, or those of its tests that `names` has, and gives their results. One without a harness is one test, which passes
 * if the program ends well. If the tests take too much memory together, they run again in two halves, each in a program of its own: a
 * program keeps much of the memory of the tests that it has run, and the elaborator has six thousand in one. */
async function runTests(run: Run, names?: readonly string[]): Promise<Ran> {
  const { program, label, env } = run;
  const finished = await runWithin(names === undefined ? run : { ...run, args: [...run.args, '--exact', ...names] });
  if (typeof finished === 'number') {
    const all = names ?? (isPlain(program) ? [] : listTests(program, env));
    if (all.length < 2) throw new Error(`${label} took more than ${run.limits.bytes / 1e9} GB with one test`);
    console.log(`${label}: ${all.length} tests took ${(finished / 1e9).toFixed(1)} GB together, so they run in two halves`);
    const half = Math.ceil(all.length / 2);
    const parts = [await runTests({ ...run, label: `${label}.1` }, all.slice(0, half)), await runTests({ ...run, label: `${label}.2` }, all.slice(half))];
    return {
      passed: parts.reduce((sum, { passed }) => sum + passed, 0),
      ignored: parts.flatMap(({ ignored }) => ignored),
      failed: new Map(parts.flatMap(({ failed }) => [...failed])),
      retried: 0,
      bytes: Math.max(...parts.map(({ bytes }) => bytes)),
    };
  }
  const { ended, output, fail } = finished;
  const { status, seconds, groupBytes: bytes } = ended;
  const results = readResults(output);
  if (results === undefined && !(isPlain(program) && status === 0)) fail(`ended with exit code ${status} and gave no result`);
  const { passed, ignored, failed } = results ?? { passed: 1, ignored: [], failed: new Map<string, string>() };
  if (status !== (failed.size === 0 ? 0 : FAILED)) fail(`ended with exit code ${status}, and ${failed.size} of its tests failed`);
  const count = passed + failed.size + ignored.length;
  if (names !== undefined && count !== names.length) fail(`ran ${count} of the ${names.length} tests that it was to run`);
  console.log(`${label}: ${passed} passed, ${failed.size} failed, ${ignored.length} ignored, ${seconds.toFixed(1)} s, ${(bytes / 1e9).toFixed(1)} GB`);
  return { passed, ignored, failed, retried: 0, bytes };
}

/** Runs a program of tests, and once more, one at a time, those of its tests that failed and need a calm machine. */
export async function runWithRetry(program: TestProgram, env: Variables, outputs: string, limits: typeof LIMITS = LIMITS): Promise<Ran> {
  const named = (ran: Ran): Ran => ({ ...ran, ignored: ran.ignored.map((test) => `${program.name} ${test}`), failed: new Map([...ran.failed].map(([test, said]) => [`${program.name} ${test}`, said])) });
  const run: Run = { program, label: program.name, args: [], threads: THREADS, env, outputs, limits };
  const first = await runTests(run);
  const again = needCalm(first.failed);
  if (again.length === 0) return named(first);
  console.log(`${program.name}: these need a calm machine, so they run again: ${again.join(', ')}`);
  const second = await runTests({ ...run, label: `${program.name}.again`, threads: 1 }, again);
  const failed = new Map([...[...first.failed].filter(([test]) => !again.includes(test)), ...second.failed]);
  return named({ passed: first.passed + second.passed, ignored: first.ignored, failed, retried: again.length, bytes: Math.max(first.bytes, second.bytes) });
}

/** Runs the tests that stand in documents. `cargo` runs them itself, a program for each crate, and all have to pass. */
export async function runDocumentTests(cargo: TestProgram, args: readonly string[], env: Variables, outputs: string, limits: typeof LIMITS = LIMITS): Promise<Ran> {
  const finished = await runWithin({ program: cargo, label: cargo.name, args, threads: THREADS, env, outputs, limits });
  if (typeof finished === 'number') throw new Error(`${cargo.name} took more than ${limits.bytes / 1e9} GB`);
  const { ended, output, fail } = finished;
  if (ended.status !== 0) fail(`ended with exit code ${ended.status}`);
  const parts = output.split(/^(?=running \d+ tests?$)/m).slice(1).map((part) => readResults(part) ?? fail('gave no result'));
  if (parts.length === 0) fail('ran no program');
  return { passed: parts.reduce((sum, { passed }) => sum + passed, 0), ignored: parts.flatMap(({ ignored }) => ignored.map((test) => `${cargo.name} ${test}`)), failed: new Map(), retried: 0, bytes: ended.groupBytes };
}
