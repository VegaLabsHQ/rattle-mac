/* Runs the official tests with our compiler: every program at -O1 and at -O3, the interpreter on the MIR of each, what the compiler
 * says of wrong programs, and the unit tests of the official crates.
 * usage: node judge/suite/run.ts [--report FILE] [--jobs COUNT] [--shard PART/PARTS] [--only PATTERN,..] [--kind RULE] [--planted COUNT]
 *        node judge/suite/run.ts --count
 *        node judge/suite/run.ts --exceptions
 * `check_programs.py` reads the official `BUILD.bazel` files and runs all but the unit tests, which `unit.ts` runs. A PATTERN is as there,
 * like `//tests/config:in_main*` or `//library/...`. With `--planted`, it also sees whether as many wrong expected outputs are noticed.
 * `--count` only counts the tests by their rules, and compares them with those that Bazel has. A failure that `failures.json` has is a
 * known one, whose defect is open in the ledger. One that `exceptions.json` has can't pass on macOS, and `--exceptions` runs only those
 * and our own programs in their place (`twins/`). This needs the toolchain of this worktree. The last line of the output is the result,
 * which `judge/run.ts` reads. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { type CrateSources, crateSources } from '../../chain/crates.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { developmentToolchain, developmentVrc } from '../../chain/toolchain.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { isObject, readObject } from '../lib/json.ts';
import { readLedger } from '../lib/ledger.ts';
import { giveOutcome, type Outcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { testCrates } from './unit.ts';

/** A test that Bazel has. */
interface OfficialTest {
  readonly name: string;
  readonly rule: string;
  /** Why it isn't run, or nothing if it is */
  readonly reason: string;
  /** The label of what declares it in a `BUILD.bazel`. A program there has a test for each level, and its own name may end like those */
  readonly label: string;
}

const ENDINGS = ['ok', 'FAILED', 'stale', 'excepted', 'not-run', 'deferred'] as const;

/** How a check ended, as `check_programs.py` writes it. A stale one passed or ran though a list says that it doesn't, an excepted one
 * failed as `failures.json` says, and a deferred one is for `unit.ts`. */
export interface Checked {
  readonly name: string;
  /** The label of the test in the `BUILD.bazel`, which has more than one check if it is a program */
  readonly test: string;
  readonly rule: string;
  readonly result: (typeof ENDINGS)[number];
  readonly note: string;
  readonly seconds: number;
}

const SUITE = import.meta.dirname;
const WORK = join(REPOSITORY, 'build/suite');
const SCRIPT = join(SUITE, 'check_programs.py');

/** What `bazel query 'kind("_test rule", //...)'` lists on x86-64 Linux, sorted by bytes (chain/hosted/answers-suite.yml). */
const BAZEL = { tests: 4448, sha256: 'a71de56ad243ec193dcded4661cf5104034a08dd50297de80cca4b248b793293' };

/** The rule whose tests `unit.ts` runs. */
const UNIT_RULE = 'rattle_test';

/** The most threads, processes and MiB that one test may have at once, and the most MiB that it may write. macOS panics when a process
 * has 6,144 threads. */
const MOST = ['512', '64', '1024', '1024'];

/** How many tests run at once. All of them together may have less than the 5 GB from which on nothing else heavy may run. */
const JOBS = '4';

/** The label before the names of our own programs, which the script finds in `build/twins` of the tree. */
const TWIN = '//build/twins:';

/** Makes the folder that the script reads: links to all of the official `rattle/`, what the bootstrap generates, and our own programs. */
export function layOutTree(folder: string, { rattle, generated }: CrateSources = crateSources()): string {
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(join(folder, 'rattle/build'), { recursive: true });
  for (const entry of readdirSync(rattle)) symlinkSync(join(rattle, entry), join(folder, 'rattle', entry));
  symlinkSync(generated, join(folder, 'rattle/build/compiler'));
  symlinkSync(join(SUITE, 'twins'), join(folder, 'rattle/build/twins'));
  return folder;
}

/** Compiles a program of one C file with the pinned clang. It is always a new file: macOS remembers the signature of one that it has
 * started, and kills it at its next start if it was written over. */
export function compileProgram(source: string, out: string): void {
  const { clang, sdk } = appleTools();
  run(clang, ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-O2', '-Wall', '-Wextra', '-Werror', '-o', `${out}.partial`, source]);
  renameSync(`${out}.partial`, out);
}

/** Reads which tests there are. */
function listTests(tree: string): OfficialTest[] {
  const lines = runText('/usr/bin/python3', ['-I', '-B', SCRIPT, '--tree', tree, '--list']).trimEnd().split('\n');
  return lines.map((line) => {
    const [name = '', rule = '', reason = '', label = ''] = line.split('\t');
    return { name, rule, reason, label };
  });
}

/** Throws unless these are the tests that Bazel has. */
export function requireAll(names: readonly string[], bazel: typeof BAZEL = BAZEL): void {
  const found = sha256(names.map((name) => `${name}\n`).toSorted((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b))).join(''));
  if (names.length !== bazel.tests || found !== bazel.sha256) throw new Error(`the script finds ${names.length} tests, and they are not the ${bazel.tests} that Bazel has`);
}

/** Counts something by its name, the most first. */
function countBy<Item>(items: readonly Item[], nameOf: (item: Item) => string): (readonly [string, number])[] {
  return [...Map.groupBy(items, nameOf)].map(([name, group]) => [name, group.length] as const).toSorted(([, a], [, b]) => b - a);
}

function describeRules(tests: readonly OfficialTest[]): string {
  const lines = countBy(tests, ({ rule, reason }) => `${rule}: ${reason === '' ? 'run' : `not run, since ${reason}`}`);
  return lines.map(([what, count]) => `${String(count).padStart(6)}  ${what}`).join('\n');
}

/** A test that is known to fail, as `check_programs.py` reads it: why, and a text that is in what it says then. */
interface Failure {
  readonly reason: string;
  readonly says: string;
}

/** Reads which tests are known to fail: patterns of their names, each with the number of an open defect and what the failure says. */
export function readFailures(file: string, repository: string = REPOSITORY): Readonly<Record<string, Failure>> {
  const defects = new Map(readLedger(repository).map(({ number, defect }) => [number, defect]));
  return Object.fromEntries(Object.entries(readObject(file)).map(([pattern, known]) => {
    const { defect: number, says } = isObject(known) ? known : {};
    const defect = typeof number === 'number' ? defects.get(number) : undefined;
    if (defect?.state !== 'open') throw new Error(`${file}: ${pattern} fails because of the defect ${number}, which is not open in the ledger`);
    if (typeof says !== 'string' || says === '') throw new Error(`${file}: ${pattern} needs a text in "says", so that another failure isn't taken for this one`);
    return [pattern, { reason: `defect ${number}`, says }];
  }));
}

function isChecked(value: unknown): value is Checked {
  if (!isObject(value)) return false;
  const texts = [value['name'], value['test'], value['rule'], value['note']];
  return texts.every((text) => typeof text === 'string') && typeof value['seconds'] === 'number' && ENDINGS.some((ending) => ending === value['result']);
}

/** How the script ends if something is wrong with a test. Python ends with 1 if the script itself fails. */
const WRONG = 3;

/** Reads the report of a script that ended with this status. Throws unless all checks are in it. */
export function readReport(status: unknown, report: string): Checked[] {
  if ((status !== 0 && status !== WRONG) || !existsSync(report)) throw new Error(`check_programs.py ended with ${status}, and not all tests were run`);
  const { checks, results } = readObject(report);
  if (!Array.isArray(results) || !results.every(isChecked) || results.length !== checks) throw new Error(`${report} is no whole report of check_programs.py`);
  return results;
}

/** Runs the script and gives how each check ended. */
async function runScript(args: readonly string[], report: string): Promise<Checked[]> {
  rmSync(report, { force: true });
  const child = spawn('/usr/bin/python3', ['-I', '-B', SCRIPT, '--report', report, ...args], { stdio: ['ignore', 'inherit', 'inherit'] });
  const [status]: unknown[] = await once(child, 'close');
  return readReport(status, report);
}

/** Runs the unit tests that the script has left, and puts how they ended in their places. */
async function runUnits(checked: readonly Checked[], known: Readonly<Record<string, Failure>>): Promise<Checked[]> {
  const labels = new Set(checked.filter(({ result }) => result === 'deferred').map(({ name }) => name));
  const units = labels.size === 0 ? [] : await testCrates((label) => labels.has(label));
  const ended = new Map(units.map((unit) => [unit.label, unit]));
  return checked.map((it): Checked => {
    if (it.result !== 'deferred') return it;
    const unit = ended.get(it.name);
    if (unit === undefined) throw new Error(`unit.ts has no test ${it.name}`);
    const { counts, problem, seconds } = unit;
    const failure = known[it.name];
    if (counts !== undefined) return { ...it, seconds, result: failure === undefined ? 'ok' : 'stale', note: `${counts['passed']} passed, ${counts['ignored']} ignored` };
    return failure !== undefined && problem.includes(failure.says) ? { ...it, seconds, result: 'excepted', note: `${failure.reason}: ${problem}` } : { ...it, seconds, result: 'FAILED', note: problem };
  });
}

/** The names that the checks of these tests have: a program is run at two levels, whatever the levels are at which Bazel builds it. */
export function expectedChecks(tests: readonly OfficialTest[]): Set<string> {
  return new Set(tests.flatMap(({ name, rule, label }) => {
    if (rule !== 'program_test' || name === `${label}_interpreter_test`) return [name];
    return [`${label}.o1`, `${label}.o3`];
  }));
}

/** The result of all checks, and of those with a wrong expected output or status. What isn't run and what fails because of a known
 * defect is counted. */
export function judge(results: readonly Checked[], planted: readonly Checked[] = []): Outcome {
  const counts: Record<string, number> = { checks: results.length };
  for (const [name, count] of countBy(results, ({ result }) => result)) counts[name] = count;
  if (planted.length > 0) counts['planted'] = planted.length;
  const wrong = results.filter(({ result }) => result === 'FAILED' || result === 'stale' || result === 'deferred').map(({ name, result }) => (result === 'stale' ? `${name} passes, though a list says that it doesn't` : name));
  // One that wasn't run says nothing of whether this judge notices anything.
  wrong.push(...planted.filter(({ result }) => result !== 'ok').map(({ name }) => name));
  if (wrong.length === 0) return { result: 'pass', counts };
  const most = 5;
  return { result: 'fail', reason: `${wrong.length} of ${results.length + planted.length} checks are wrong: ${wrong.slice(0, most).join(', ')}${wrong.length > most ? ', ..' : ''}`, counts };
}

/** An entry of `exceptions.json`. The script checks the whole file. */
interface Exception {
  readonly tests: string;
  readonly kind: string;
  readonly reason: string;
  readonly noTwin?: string;
}

/** Says how many tests of each kind can't pass here, and which have no program of ours in their place. */
export function describeExceptions(exceptions: readonly Exception[], results: readonly Checked[]): string {
  const official = results.filter(({ test }) => !test.startsWith(TWIN));
  const testsOf = ({ tests }: Exception): Set<string> => new Set(official.filter(({ name }) => matchesGlob(name, tests)).map(({ test }) => test));
  const byKind = [...Map.groupBy(exceptions, ({ kind }) => kind)].map(([kind, own]) => [kind, own.reduce((sum, it) => sum + testsOf(it).size, 0)] as const);
  const twins = results.filter(({ test }) => test.startsWith(TWIN));
  const list = (title: string, lines: readonly string[]): string[] => [`${title}: ${lines.length}`, ...lines.map((line) => `        ${line}`)];
  return [
    ...byKind.map(([kind, count]) => `${String(count).padStart(6)}  ${kind}`),
    `${String(byKind.reduce((sum, [, count]) => sum + count, 0)).padStart(6)}  in all`,
    `${String(new Set(twins.map(({ test }) => test)).size).padStart(6)}  programs of our own in their place, of whose ${twins.length} checks ${twins.filter(({ result }) => result === 'ok').length} pass`,
    ...list('without a twin', exceptions.flatMap((it) => (it.noTwin === undefined ? [] : [`${it.tests}: ${it.noTwin}`]))),
    ...list('exceptions that pass', official.filter(({ result }) => result === 'stale').map(({ name }) => name)),
  ].join('\n');
}

function isException(value: unknown): value is Exception {
  return isObject(value) && ['tests', 'kind', 'reason'].every((name) => typeof value[name] === 'string') && ['undefined', 'string'].includes(typeof value['noTwin']);
}

/** Whether a name has the form of a pattern, as Python's `fnmatch` reads those of the lists: `*` is any text and `?` one character. */
function matchesGlob(name: string, pattern: string): boolean {
  const parts = [...pattern].map((c) => (c === '*' ? '.*' : c === '?' ? '.' : RegExp.escape(c)));
  return new RegExp(`^${parts.join('')}$`).test(name);
}

/** Says why checks weren't run, and which passed though something was different. */
function describeOthers(results: readonly Checked[]): string {
  const others = results.filter(({ result, note, rule }) => result === 'not-run' || (result === 'ok' && note !== '' && rule !== UNIT_RULE));
  return countBy(others, ({ rule, result, note }) => `${rule}: ${result}, ${note}`).map(([what, count]) => `${String(count).padStart(6)}  ${what}`).join('\n');
}

if (import.meta.main) {
  const text = { type: 'string' } as const;
  const flag = { type: 'boolean', default: false } as const;
  const options = { report: text, jobs: { ...text, default: JOBS }, shard: text, only: text, kind: text, planted: text, count: flag, exceptions: flag } as const;
  const { report, jobs, shard, only, kind, planted, count, exceptions: isOnlyExceptions } = parseArgs({ options }).values;
  const tree = layOutTree(join(WORK, 'tree'));
  const tests = listTests(tree);
  requireAll(tests.map(({ name }) => name));
  console.log(describeRules(tests));
  if (count) {
    giveOutcome({ result: 'pass', counts: { tests: tests.length, rules: new Set(tests.map(({ rule }) => rule)).size } });
  } else {
    // Both are the same for all programs, so they are made before many start at once.
    developmentVrc();
    const guard = join(WORK, 'guard');
    compileProgram(join(SUITE, 'guard.c'), guard);
    const known = readFailures(join(SUITE, 'failures.json'));
    const failures = join(WORK, 'known.json');
    writeFileSync(failures, JSON.stringify(known));
    const exceptions = join(SUITE, 'exceptions.json');

    const patterns = only === undefined ? [] : only.split(',');
    const isAll = !isOnlyExceptions && [shard, only, kind].every((option) => option === undefined);
    const chosen = Object.entries({ jobs, shard, kind }).flatMap(([name, value]) => (value === undefined ? [] : [`--${name}`, value]));
    const addresses = runText(guard, ['--address-space']).trim();
    const words = ['--tree', tree, '--backend', 'arm64', '--address-space', addresses, ...(isOnlyExceptions ? ['--only-exceptions'] : []), '--compiler', developmentToolchain().rattle, '--cache', join(WORK, 'programs')];
    const all = [...words, ...[guard, ...MOST].map((word) => `--guard=${word}`), ...chosen, '--exceptions', exceptions, '--failures', failures];
    const results = await runUnits(await runScript([...all, ...patterns], join(WORK, 'checked.json')), known);
    const noticed = planted === undefined ? [] : await runScript([...all, '--planted', planted, ...patterns], join(WORK, 'planted.json'));
    if (report !== undefined) {
      mkdirSync(dirname(resolve(report)), { recursive: true });
      const rules = Object.fromEntries(countBy(tests, ({ rule }) => rule));
      writeFileSync(report, `${JSON.stringify({ official: { tests: tests.length, rules }, results, planted: noticed }, null, 1)}\n`);
    }
    if (isAll) {
      const [expected, found] = [expectedChecks(tests), new Set(results.filter(({ test }) => !test.startsWith(TWIN)).map(({ name }) => name))];
      const other = [...expected.symmetricDifference(found)];
      if (other.length > 0) throw new Error(`these were left out, or are no checks of the official tests: ${other.join(', ')}`);
    }
    console.log(describeOthers(results));
    if (isOnlyExceptions) {
      const entries: unknown = JSON.parse(readFileSync(exceptions, 'utf8'));
      if (!Array.isArray(entries) || !entries.every(isException)) throw new Error(`${exceptions} is no list of exceptions`);
      console.log(describeExceptions(entries, results));
    }
    giveOutcome(judge(results, noticed));
  }
}
