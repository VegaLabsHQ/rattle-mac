/* Runs programs that LLVM is known to compile wrong, with the pinned clang of Apple and with the newer LLVM, and compares what they print
 * with the right answers.
 * usage: node judge/llvm-known/run.ts [--only NAME,..]
 * `index.json` has all issues of LLVM with the labels `miscompilation` and `backend:AArch64`, and a few others. A program is two modules:
 * `NAME.ll` with the code that goes wrong, and `NAME.main.ll`, which calls it and prints. They are compiled on their own, so that clang
 * knows nothing of the arguments. The answers are from the issues or from the language reference of LLVM, and never from a compiler.
 * `llubi`, which interprets IR, gives the same for all that it can run.
 * The list says which results are wrong. Another one is a failure, also if a compiler gets something right that it didn't before. What
 * Apple's clang gets wrong must say why it can't be in our programs, which test shows that our IR avoids it, or which open defect it is.
 * The last line of the output is the result, which `judge/run.ts` reads. */
import { execFile } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { parseArgs, promisify } from 'node:util';
import { compileFlags } from '../../chain/lib/clang.ts';
import { inParallel, type Limits, within } from '../../chain/lib/measure.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { isObject, readObject } from '../lib/json.ts';
import { readLedger } from '../lib/ledger.ts';
import { failure, giveOutcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';

const FOLDER = import.meta.dirname;
const WORK = join(REPOSITORY, 'build/llvm-known');

const COMPILERS = ['apple', 'llvm'] as const;
const LEVELS = ['O0', 'O1', 'O2', 'O3'] as const;
type Compiler = (typeof COMPILERS)[number];
type Level = (typeof LEVELS)[number];

/** The endings of the two modules of a program. */
const MODULES = ['ll', 'main.ll'] as const;

/** The levels at which something here is compiled. */
const OWN_LEVELS: readonly Level[] = ['O1', 'O2', 'O3'];

/** The ways in which a program can be wrong: there is none, since the compiler failed, or it didn't end as it should, or it printed something
 * else. One that turns into another is news: a compiler that failed may give a wrong program now. */
const WAYS_TO_BE_WRONG = ['no program', 'ended', 'printed'] as const;
type How = (typeof WAYS_TO_BE_WRONG)[number];

/** What a program did that is wrong. */
export interface Wrong {
  readonly how: How;
  readonly what: string;
}

/** Why it is no harm that Apple's clang gets a program wrong. */
export type Reach =
  /** Why the IR of the translator can't become this */
  | { readonly unreachable: string }
  /** The test that shows that the translator avoids it in all code, as `FILE::NAME` */
  | { readonly rule: string }
  /** The number of an open defect in the ledger. It is known harm, then */
  | { readonly defect: number };

/** A program, and what is known of it. */
export interface Known {
  /** Where it is described */
  readonly source: string;
  /** The name of its files */
  readonly program: string;
  /** The right output */
  readonly expected: string;
  readonly levels: readonly Level[];
  /** Options for clang beside the level */
  readonly options: readonly string[];
  /** The levels at which each compiler gives something else */
  readonly wrong: Readonly<Record<Compiler, readonly Level[]>>;
  /** How it is wrong there. The list only has it if it isn't `printed` */
  readonly how: Readonly<Record<Compiler, How>>;
  readonly reach: Reach | undefined;
}

/** How many programs of each compiler are compiled or run at once. Both compilers work at the same time. */
const JOBS = 3;

/** What a program may take. Some wrong ones never end, and the right ones take a tenth of a second at most. */
const LIMITS: Limits = { seconds: 2, bytes: 2 ** 30 };
const MOST_MILLISECONDS = 60_000;

/** Clang takes a second. */
const MOST_COMPILING = 120_000;

/** How much of a wrong output is shown. */
const SHOWN = 100;

function levelsOf(value: unknown): Level[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const levels = LEVELS.filter((level) => value.includes(level));
  return levels.length === value.length && levels.length > 0 ? levels : undefined;
}

function readReach(value: unknown): Reach | undefined {
  if (!isObject(value) || Object.keys(value).length !== 1) return undefined;
  const { unreachable, rule, defect } = value;
  if (typeof unreachable === 'string' && unreachable !== '') return { unreachable };
  if (typeof rule === 'string' && rule !== '') return { rule };
  return typeof defect === 'number' ? { defect } : undefined;
}

/** Reads the list. All programs are in it, and each issue without one says why. */
export function readIndex(file: string): { readonly programs: readonly Known[]; readonly leftOut: number } {
  const { issues } = readObject(file);
  if (!Array.isArray(issues)) throw new Error(`${file} has no list of issues`);
  const programs: Known[] = [];
  const sources = new Set<unknown>();
  for (const issue of issues) {
    if (!isObject(issue) || typeof issue['source'] !== 'string') throw new Error(`${file} has an issue without a source`);
    const { source, program, expected, options = [], leftOut, wrong = {}, how = {}, answer } = issue;
    const check: (isRight: boolean, rule: string) => asserts isRight = (isRight, rule) => {
      if (!isRight) throw new Error(`${file}: ${source} ${rule}`);
    };
    check(!sources.has(source), 'is there twice');
    sources.add(source);
    if (program === undefined) {
      check(typeof leftOut === 'string' && leftOut !== '', 'has no program and doesn\'t say why');
      continue;
    }
    const levels = issue['levels'] === undefined ? OWN_LEVELS : levelsOf(issue['levels']);
    check(typeof program === 'string' && typeof expected === 'string' && expected !== '', 'has no right output');
    check(typeof answer === 'string' && answer !== '', 'doesn\'t say who knows the right output');
    check(levels !== undefined && Array.isArray(options) && isObject(wrong), 'has levels, options or wrong results that are none');
    const wrongOf = (compiler: Compiler): Level[] => {
      if (wrong[compiler] === undefined) return [];
      const own = levelsOf(wrong[compiler]);
      check(own?.every((level) => levels.includes(level)) === true, `has levels for ${compiler} that are none`);
      return own;
    };
    const howOf = (compiler: Compiler): How => {
      const own = isObject(how) ? WAYS_TO_BE_WRONG.find((one) => one === (how[compiler] ?? 'printed')) : undefined;
      check(own !== undefined && (own === 'printed' || wrongOf(compiler).length > 0), `doesn't say how it is wrong with ${compiler}`);
      return own;
    };
    const all = { apple: wrongOf('apple'), llvm: wrongOf('llvm') };
    const reach = readReach(issue['reach']);
    // Nothing here is compiled at -O0.
    const isWrongHere = all.apple.some((level) => OWN_LEVELS.includes(level));
    check(isWrongHere === (reach !== undefined), isWrongHere ? 'is wrong with the clang that programs are compiled with, and doesn\'t say whether they can have this' : 'has a "reach", but is right with that clang');
    programs.push({ source, program, expected, levels, options: options.map(String), wrong: all, how: { apple: howOf('apple'), llvm: howOf('llvm') }, reach });
  }
  return { programs, leftOut: issues.length - programs.length };
}

/** What is wrong with the reason why it is no harm that Apple's clang gets something wrong. */
export function checkReach({ source, reach }: Pick<Known, 'source' | 'reach'>, openDefects: ReadonlySet<number>, repository: string = REPOSITORY): string[] {
  if (reach === undefined || 'unreachable' in reach) return [];
  if ('defect' in reach) return openDefects.has(reach.defect) ? [] : [`${source} is the defect ${reach.defect}, which is not open in the ledger`];
  const [file = '', name = ''] = reach.rule.split('::');
  const path = join(repository, file);
  return name !== '' && existsSync(path) && readFileSync(path, 'utf8').includes(`"${name}"`) ? [] : [`${source} names the test ${reach.rule}, which isn't there`];
}

const start = promisify(execFile);

/** What a program that failed to start or to end says. */
function endingOf(error: unknown): string {
  if (!(error instanceof Error)) throw error;
  const { signal, code, stderr } = { signal: undefined, code: undefined, stderr: '', ...error };
  return `${signal ?? `exit code ${code}`} ${String(stderr).trim().split('\n')[0] ?? ''}`.trim();
}

/** The names that a module defines. */
const DEFINED = /^(?:define\b[^@\n]*|)@([\w.$]+)(?=\(| *=)/gm;

/** Gives both modules of a program with other names for what they define, so that all programs can be in one executable. */
export function withOwnNames(modules: readonly string[], own: string): string[] {
  const names = new Set(modules.flatMap((text) => [...text.matchAll(DEFINED)].map(([, name]) => name)));
  return modules.map((text) => text.replaceAll(/@([\w.$]+)/g, (all, name: string) => (names.has(name) ? `${all}.${own}` : all)));
}

/** A compiler with a level. */
interface Way {
  readonly compiler: Compiler;
  readonly level: Level;
}

/** Compiles all programs that have this level, makes one executable of them, and runs each. Gives what happened to those that don't print
 * what is right. macOS looks at each new executable for half a second, so one for each program would take most of the time. */
async function runAll(all: readonly Known[], { compiler, level }: Way, work: string): Promise<Map<Known, Wrong>> {
  const { clang, ld, sdk } = appleTools();
  const { llvm, minimumMacos } = readPins().tools;
  const command = compiler === 'apple' ? clang : join(homedir(), `.cache/vega/llvm-${llvm}/bin/clang`);
  const folder = join(work, `${compiler}-${level}`);
  mkdirSync(folder);
  const compile = (args: readonly string[]): Promise<unknown> =>
    start(command, ['-isysroot', sdk, `-mmacosx-version-min=${minimumMacos}`, `-${level}`, '-ffp-contract=off', '-Wno-override-module', '-fno-crash-diagnostics', ...args], { cwd: folder, timeout: MOST_COMPILING, killSignal: 'SIGKILL', env: { PATH: '/usr/bin:/bin', TMPDIR: folder } });

  const wrong = new Map<Known, Wrong>();
  const own = all.filter(({ levels }) => levels.includes(level));
  await inParallel([...own.entries()], JOBS, async ([number, known]) => {
    const files = MODULES.map((ending) => join(folder, `${known.program}.${ending}`));
    const texts = withOwnNames(MODULES.map((ending) => readFileSync(join(FOLDER, `${known.program}.${ending}`), 'utf8')), String(number));
    for (const [index, file] of files.entries()) writeFileSync(file, texts[index] ?? '');
    await compile([...known.options, '-c', ...files]).catch((error: unknown) => wrong.set(known, { how: 'no program', what: `there is no program: ${endingOf(error)}` }));
  });

  const built = [...own.entries()].filter(([, known]) => !wrong.has(known));
  const entries = built.map(([number]) => `int main_${number}(void) __asm__("_main.${number}");`);
  const cases = built.map(([number]) => `    case ${number}: return main_${number}();`);
  writeFileSync(join(folder, 'choose.c'), ['#include <stdlib.h>', ...entries, 'int main(int count, char **words) {', '  switch (count == 2 ? atoi(words[1]) : -1) {', ...cases, '  }', '  return 99;', '}', ''].join('\n'));
  await compile(['choose.c', ...built.flatMap(([, { program }]) => MODULES.map((ending) => `${program}.${ending.replace(/ll$/, 'o')}`)), `--ld-path=${ld}`, '-o', 'programs']);

  await inParallel(built, JOBS, async ([number, known]) => {
    const [first, ...rest] = within(LIMITS);
    try {
      const { stdout } = await start(first, [...rest, join(folder, 'programs'), String(number)], { timeout: MOST_MILLISECONDS, killSignal: 'SIGKILL' });
      if (stdout !== known.expected) wrong.set(known, { how: 'printed', what: `it printed ${JSON.stringify(stdout.slice(0, SHOWN))}` });
    } catch (error) {
      wrong.set(known, { how: 'ended', what: `it ended with ${endingOf(error)}` });
    }
  });
  return wrong;
}

/** Says what is wrong if a compiler gives something else than the list has, or is wrong in another way. */
export function compareWrong(known: Known, compiler: Compiler, found: ReadonlyMap<Level, Wrong>): string[] {
  return known.levels.flatMap((level) => {
    const [is, was] = [found.get(level), known.wrong[compiler].includes(level)];
    const place = `${known.source} with ${compiler} at -${level}`;
    if (is !== undefined && was) return is.how === known.how[compiler] ? [] : [`${place} is wrong in another way than index.json says, "${known.how[compiler]}": ${is.what}`];
    if (is === undefined && !was) return [];
    return [is === undefined ? `${place} is right now, and index.json says that it is wrong` : `${place} is wrong, and index.json doesn't say so: ${is.what}`];
  });
}

async function main(): Promise<void> {
  const { values } = parseArgs({ options: { only: { type: 'string' } } });
  const { programs, leftOut } = readIndex(join(FOLDER, 'index.json'));
  const only = values.only?.split(',');
  const chosen = programs.filter(({ program }) => only?.includes(program) ?? true);
  if (chosen.length === 0) throw new Error(`no program is named ${values.only}`);
  const bad: string[] = [];
  const own = new Set(programs.flatMap(({ program }) => MODULES.map((ending) => `${program}.${ending}`)));
  const there = new Set(readdirSync(FOLDER).filter((file) => file.endsWith('.ll')));
  for (const file of own.symmetricDifference(there)) bad.push(`${file} is ${there.has(file) ? 'not in index.json' : 'missing'}`);
  for (const level of ['O1', 'O2', 'O3'] as const) if (compileFlags(level).includes('-O0')) bad.push(`vrc/config/profile.json compiles ${level} with -O0`);
  const open = new Set(readLedger(REPOSITORY).filter(({ defect }) => defect.state === 'open').map(({ number }) => number));
  for (const known of chosen) bad.push(...checkReach(known, open));

  mkdirSync(WORK, { recursive: true });
  const work = mkdtempSync(join(WORK, 'work-'));
  const wrong = { apple: 0, llvm: 0 };
  let runs = 0;
  try {
    const found = new Map(chosen.map((known) => [known, { apple: new Map<Level, Wrong>(), llvm: new Map<Level, Wrong>() }]));
    for (const level of LEVELS.filter((one) => chosen.some(({ levels }) => levels.includes(one)))) {
      await Promise.all(COMPILERS.map(async (compiler) => {
        for (const [known, what] of await runAll(chosen, { compiler, level }, work)) found.get(known)?.[compiler].set(level, what);
      }));
    }
    for (const [known, all] of found) {
      for (const compiler of COMPILERS) {
        const own = all[compiler];
        runs += known.levels.length;
        wrong[compiler] += own.size;
        if (own.size > 0) console.log(`${known.source.padEnd(28)} ${compiler.padEnd(5)} wrong at ${[...own.keys()].join(', ')}: ${[...own.values()][0]?.what}`);
        bad.push(...compareWrong(known, compiler, own));
      }
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  const counts = { programs: chosen.length, 'left out': leftOut, runs, 'wrong with apple': wrong.apple, 'wrong with llvm': wrong.llvm };
  giveOutcome(bad.length === 0 ? { result: 'pass', counts } : { ...failure(bad.join('. ')), counts });
}

if (import.meta.main) await main();
