/* Looks for undefined behavior in the IR that the translator makes, with LLVM's interpreter for it.
 * usage: node judge/ub/run.ts [--programs COUNT] [--first SEED] [--jobs COUNT]
 *          interprets the programs of so many seeds of the official generator (`judge/mir`)
 *        node judge/ub/run.ts --seeds FIRST..LAST
 *          does this for some seeds in one process, and says what is wrong with each program
 * The official interpreter says of each program what it prints, and that it is without fault. So if `llubi` reports anything, the translator
 * has made a promise to LLVM that the program doesn't keep. That is a defect of severity 1, also if every clang compiles it right today.
 * `README.md` says which promises `llubi` doesn't look at.
 * The last line of the output is the result, which `judge/run.ts` reads. */
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { hashOf, keptFile } from '../../chain/lib/kept.ts';
import { inParallel } from '../../chain/lib/measure.ts';
import { run } from '../../chain/lib/run.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { runProcess } from '../lib/process.ts';
import { type Counts, giveOutcome, type Outcome, readOutcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { translate } from '../mir/lib/programs.ts';
import { describeRange, generateSeeds, parseSeeds, type Range, splitRanges } from '../mir/lib/seeds.ts';
import { ensureTools } from '../mir/lib/tools.ts';
import { enterProgram, withStandins } from './standins.ts';

const USAGE = 'usage: node judge/ub/run.ts [--programs COUNT] [--first SEED] [--jobs COUNT] | --seeds FIRST..LAST';

const WORK = join(REPOSITORY, 'build/ub');

/** The programs that one process interprets. */
const AT_ONCE = 50;
/** The most seconds for those. They need a tenth of it. */
const BATCH_SECONDS = 600;
/** What a batch may take with all that it starts, in bytes. */
const BATCH_BYTES = 2e9;

/** The most that a program may do: instructions, bytes of memory, and calls inside one another. Those that call themselves without an end
 * need all of the last, which costs most of the time here. If another needed more, it would seem to end too early, and be reported. */
const LIMITS = ['--max-steps=200000000', '--max-mem=1073741824', '--max-stack-depth=250'];
/** How long that may take, in milliseconds. */
const MOST_INTERPRETING = 120_000;

/** What `llubi` writes before what is undefined. */
const REPORT = 'Immediate UB detected: ';

/** What it writes when a program calls itself without an end. Our runtime ends such a program as a shell tells of SIGTRAP. */
const NO_STACK = 'Error: Maximum stack depth exceeded.';
const NO_STACK_STATUS = 133;
/** The start of a line that says why the interpreter stopped. */
const STOPPED = /^(?:Error|Unrecognized|Immediate)/;

/** The start of each line that tells of a program. */
const PROBLEM = 'problem: ';

function llvm(name: string): string {
  return join(homedir(), `.cache/vega/llvm-${readPins().tools.llvm}/bin`, name);
}

/** What came out for one program. */
export interface Interpreted {
  /** `undefined` if it does something undefined, and `other` if it couldn't be interpreted or prints something else */
  readonly kind: 'pass' | 'undefined' | 'other';
  readonly what: string;
}

/** Reads what `llubi` made of a program that should print something and then end with a status. */
export function readInterpreted(run: { readonly status: number | null; readonly stdout: Buffer; readonly stderr: string }, expected: Buffer): Interpreted {
  const { stdout, stderr } = run;
  const lines = stderr.split('\n');
  const report = lines.find((line) => line.startsWith(REPORT));
  const place = lines.find((line) => line.startsWith('#0 '))?.slice(2).trim() ?? 'an unknown place';
  if (report !== undefined) return { kind: 'undefined', what: `${report.slice(REPORT.length)} It is at ${place}` };
  const hasNoStack = lines.includes(NO_STACK);
  const status = hasNoStack ? NO_STACK_STATUS : run.status;
  if (status === null || (stderr !== '' && !hasNoStack)) return { kind: 'other', what: `it could not be interpreted: ${lines.find((line) => STOPPED.test(line)) ?? 'it gave no reason'}` };
  if (Buffer.concat([stdout, Buffer.from(`${status}\n`)]).equals(expected)) return { kind: 'pass', what: '' };
  return { kind: 'other', what: `it wrote ${stdout.length} bytes and ended with ${status}, which isn't what the official interpreter says` };
}

/** Compiles the functions that programs call here, to a file for each. They are those of `runtime.ll` and `standins.c`. */
export function compileOwn(folder: string): string[] {
  const out = join(folder, 'standins.ll');
  // A function that clang knows would become the instruction again that it stands in for.
  const flags = ['-O1', '-fno-builtin', '-fno-strict-aliasing', '-fwrapv', '-fwrapv-pointer', '-ffp-contract=off', '-Wall', '-Wextra', '-Werror'];
  const { sdk } = appleTools();
  run(llvm('clang'), ['--target=arm64-apple-macosx14.4.0', '-isysroot', sdk, ...flags, '-S', '-emit-llvm', join(import.meta.dirname, 'standins.c'), '-o', out]);
  return [join(import.meta.dirname, 'runtime.ll'), out];
}

/** Interprets a program whose modules are given, with what it calls. One that has passed isn't interpreted again. */
export function interpret(name: string, modules: readonly string[], own: readonly string[], work: string, expected: Buffer): Interpreted {
  const [main, all] = [join(work, `${name}.main.ll`), join(work, `${name}.bc`)];
  const texts = modules.map((module) => readFileSync(module, 'utf8'));
  writeFileSync(main, enterProgram(name, texts));
  for (const [index, module] of modules.entries()) writeFileSync(module, withStandins(texts[index] ?? ''));
  const pass = join(work, `${name}.pass`);
  writeFileSync(pass, expected);
  const kept = keptFile(['interpreted', hashOf(llvm('llvm-link')), hashOf(llvm('llubi')), ...LIMITS], [...modules, main, ...own, pass]);
  if (kept?.take(pass)) return { kind: 'pass', what: '' };
  const linked = spawnSync(llvm('llvm-link'), [...modules, main, ...own, '-o', all], { encoding: 'utf8' });
  if (linked.status !== 0) return { kind: 'other', what: `its modules could not be linked: ${linked.stderr.split('\n')[0]}` };
  const { status, stdout, stderr, error } = spawnSync(llvm('llubi'), [...LIMITS, all], { timeout: MOST_INTERPRETING, maxBuffer: 64 << 20 });
  rmSync(all);
  if (error !== undefined) return { kind: 'other', what: `it could not be interpreted: ${error.message}` };
  const interpreted = readInterpreted({ status, stdout, stderr: stderr.toString() }, expected);
  if (interpreted.kind === 'pass') kept?.keep(pass);
  return interpreted;
}

/** Gives the modules of each program. The translator names them `NAME.NUMBER.ll`. One that it hasn't refused has at least one. */
export function modulesOf(names: readonly string[], files: readonly string[]): Map<string, string[]> {
  const all = Map.groupBy(files.toSorted(), (file) => file.slice(0, file.indexOf('.')));
  return new Map(names.map((name) => [name, all.get(name) ?? []]));
}

/** Interprets the program of each seed in one process, and prints what is wrong. */
async function judgeSeeds(seeds: Range): Promise<Outcome> {
  const tools = await ensureTools();
  mkdirSync(WORK, { recursive: true });
  const work = mkdtempSync(join(WORK, 'seeds-'));
  try {
    const problems = generateSeeds(tools, seeds, work);
    for (const { what } of problems) console.log(`${PROBLEM}${what}`);
    if (problems.length > 0) return { result: 'fail', reason: problems[0]?.what ?? '', counts: {} };
    const names = Array.from({ length: seeds.last - seeds.first + 1 }, (_, index) => String(seeds.first + index));
    const modules = join(work, 'modules');
    const refused = translate({ tools, ways: [], work, jobs: 1 }, { folder: work, names }, 'O3', modules);
    const own = compileOwn(work);
    const isRefused = new Set(refused.map(({ name }) => name));
    const counts = { programs: names.length, undefined: 0, other: refused.length };
    const reasons = refused.map(({ name, what }) => `seed ${name}: the translator refused it: ${what}`);
    for (const [name, files] of modulesOf(names.filter((it) => !isRefused.has(it)), readdirSync(modules))) {
      const { kind, what }: Interpreted = files.length === 0 ? { kind: 'other', what: 'the translator wrote no module' } : interpret(name, files.map((file) => join(modules, file)), own, work, readFileSync(join(work, `${name}.expected`)));
      if (kind === 'pass') continue;
      counts[kind] += 1;
      reasons.push(`seed ${name}: ${kind === 'undefined' ? 'undefined behavior: ' : ''}${what}`);
    }
    for (const reason of reasons) console.log(`${PROBLEM}${reason}`);
    const [first] = reasons;
    return first === undefined ? { result: 'pass', counts } : { result: 'fail', reason: first, counts };
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** Interprets the programs of all seeds, many at once. */
async function judgeAll(range: Range, jobs: number): Promise<Outcome> {
  await ensureTools();
  const outputs = join(WORK, 'output');
  mkdirSync(outputs, { recursive: true });
  const counts: Record<string, number> = {};
  const reasons: string[] = [];
  await inParallel(splitRanges([range], AT_ONCE), jobs, async (seeds) => {
    const [output, errors] = [join(outputs, `${describeRange(seeds)}.out`), join(outputs, `${describeRange(seeds)}.err`)];
    const command = [process.execPath, join(import.meta.dirname, 'run.ts'), '--seeds', describeRange(seeds)];
    const { outcome } = readOutcome(await runProcess({ command, prefix: [], cwd: REPOSITORY, seconds: BATCH_SECONDS, bytes: BATCH_BYTES, output, errors }), output, errors);
    for (const [name, count] of Object.entries(outcome.counts)) counts[name] = (counts[name] ?? 0) + count;
    if (outcome.result === 'pass') return;
    reasons.push(outcome.reason);
    const lines = readFileSync(output, 'utf8').split('\n').filter((line) => line.startsWith(PROBLEM));
    console.log((lines.length > 0 ? lines : [`${describeRange(seeds)}: ${outcome.reason}`]).join('\n'));
  });
  const all: Counts = counts;
  const [first] = reasons;
  if (first === undefined) return { result: 'pass', counts: all };
  return { result: 'fail', reason: `${counts['undefined'] ?? 0} programs have undefined behavior, and ${counts['other'] ?? 0} have another problem. The first is ${first}`, counts: all };
}

async function main(): Promise<void> {
  const text = { type: 'string' } as const;
  const { values } = parseArgs({ options: { programs: { ...text, default: '2000' }, first: { ...text, default: '1' }, jobs: { ...text, default: '8' }, seeds: text } });
  if (values.seeds !== undefined) {
    const [seeds, another] = parseSeeds(values.seeds);
    if (seeds === undefined || another !== undefined) throw new Error(USAGE);
    giveOutcome(await judgeSeeds(seeds));
    return;
  }
  const [programs, first, jobs] = [values.programs, values.first, values.jobs].map(Number);
  if (![programs, first, jobs].every((it) => Number.isInteger(it) && (it ?? 0) > 0) || programs === undefined || first === undefined || jobs === undefined) throw new Error(USAGE);
  giveOutcome(await judgeAll({ first, last: first + programs - 1 }, jobs));
}

if (import.meta.main) await main();
