/* Compares the official test programs that are written in the Rust dialect, as far as rustc accepts them. */
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { crateSources } from '../../../chain/crates.ts';
import { runText } from '../../../chain/lib/run.ts';
import { type Difference, differenceOf } from './compare.ts';
import { type Builds, buildRattle, buildRust, checkRust, type Crate, RATTLE_LEVELS, RUST_LEVELS } from './compilers.ts';
import { isStopped, runAll, type Way } from './runs.ts';
import { type Tools, WORK } from './tools.ts';

/** A crate of the official tests, as `dialect_programs.py` describes it. */
interface OfficialCrate {
  readonly name: string;
  /** The path of its root module from the official `rattle/` */
  readonly root: string;
  readonly dependencies: readonly string[];
  readonly edition: number;
  readonly features: readonly string[];
  readonly env: Readonly<Record<string, string>>;
  readonly debugAssertions: boolean;
}

/** A program of the official tests. */
export interface OfficialProgram {
  readonly label: string;
  readonly isInterpreted: boolean;
}

/** The programs, all crates that they need, and the programs that need what the runner here doesn't give, with what that is. */
export interface OfficialPrograms {
  readonly programs: readonly OfficialProgram[];
  readonly crates: Readonly<Record<string, OfficialCrate>>;
  readonly leftOut: Readonly<Record<string, string>>;
}

/** What came of a program. */
export type DialectVerdict =
  | { readonly label: string; readonly result: 'same'; /** Whether it had too much of something in some way */ readonly isStopped: boolean }
  | { readonly label: string; readonly result: 'refused'; readonly why: string }
  | { readonly label: string; readonly result: 'different'; readonly difference: Difference; readonly errors: Readonly<Partial<Record<Way, string>>> };

/** How much of what a program that differs has written to its standard error is kept for a reader. */
const SHOWN_ERRORS = 600;

/** Where the library's crates are in a label. */
const LIBRARY = /^\/\/library\/(\w+):\1$/;

/** The folder in that of a program which leads to the official sources. */
const OFFICIAL = 'official';

/** Marks that only say what is proved of the code after them, and how a crate's root says that it is in the dialect. rustc knows none. */
const MARKS = /#!?\[(?:dialect\(Rust\)|targets\([^)]*\)|total|partial|never_panics|unconfined)\]/g;

/** Lists the programs. */
export function officialPrograms(): OfficialPrograms {
  return JSON.parse(runText('/usr/bin/python3', ['-I', '-B', join(import.meta.dirname, '../dialect_programs.py'), crateSources().rattle]));
}

/** A `main` that gives a number, which rustc wants to be an `ExitCode`. */
const NUMBER_MAIN = /^((?:pub )?)fn main\(\) -> u8\b/m;

/** Spells a source for rustc. */
function forRust(source: string): string {
  return source.replace(MARKS, '').replace(NUMBER_MAIN, 'fn main() -> std::process::ExitCode { std::process::ExitCode::from(number_main()) } $1fn number_main() -> u8');
}

/** Copies the folder of a crate's root for rustc, which reads only files whose names end in `.rs`. */
function copyForRust(from: string, to: string): void {
  mkdirSync(to, { recursive: true });
  for (const entry of readdirSync(from)) {
    const [source, target] = [join(from, entry), join(to, entry)];
    if (statSync(source).isDirectory()) copyForRust(source, target);
    else if (/\.r[st]$/.test(entry)) writeFileSync(target.replace(/\.rt$/, '.rs'), forRust(readFileSync(source, 'utf8')));
    else {
      copyFileSync(source, target);
    }
  }
}

/** The crates of a program, each after those that it uses. */
function cratesOf({ crates }: OfficialPrograms, label: string): { readonly label: string; readonly own: OfficialCrate }[] {
  const found = new Map<string, OfficialCrate>();
  const add = (one: string): void => {
    if (found.has(one) || LIBRARY.test(one)) return;
    const own = crates[one];
    if (own === undefined) throw new Error(`no crate has the label ${one}`);
    own.dependencies.forEach(add);
    found.set(one, own);
  };
  add(label);
  return [...found].map(([key, own]) => ({ label: key, own }));
}

/** Describes the crates for the compilers, and copies their sources for rustc. */
function layOut(folder: string, all: OfficialPrograms, label: string): Crate[] {
  const { rattle } = crateSources();
  const crates = cratesOf(all, label);
  symlinkSync(rattle, join(folder, OFFICIAL));
  return crates.map(({ own }): Crate => {
    const { name, root, dependencies, edition, features, env, debugAssertions } = own;
    // A program may look at the path of its source, so that ends as it does for our compiler.
    const copied = join('rust', dirname(root));
    if (!existsSync(join(folder, copied))) copyForRust(join(rattle, dirname(root)), join(folder, copied));
    const library = dependencies.flatMap((one) => LIBRARY.exec(one)?.[1] ?? []);
    const below = crates.filter((one) => dependencies.includes(one.label)).map((one) => one.own.name);
    return { name, rust: join(copied, basename(root).replace(/\.rt$/, '.rs')), rattle: join(OFFICIAL, root), dependencies: below, library, edition, features, env, debugAssertions, isForeign: false };
  });
}

/** Compares one program. It is one that our compiler accepts, since the official tests have it run. */
export async function judgeOfficial(all: OfficialPrograms, { label, isInterpreted }: OfficialProgram, tools: Tools, vrc: string, store: string): Promise<DialectVerdict> {
  const folder = join(WORK, 'work', `dialect-${label.replace(/\W+/g, '-')}-${process.pid}`);
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  try {
    const builds: Builds = { folder, crates: layOut(folder, all, label), settled: [], toolchain: tools.toolchain, vrc, store, end: tools.end };
    const refused = (messages: readonly string[]): DialectVerdict => ({ label, result: 'refused', why: messages[0] ?? 'no reason' });
    for (const { name } of builds.crates) {
      const refusals = await checkRust(builds, name);
      if (refusals !== undefined) return refused([...refusals.placed.map(({ message }) => message), ...refusals.others]);
    }
    const programs = new Map<string, string>();
    for (const level of RUST_LEVELS) {
      const built = await buildRust(builds, level);
      if (typeof built !== 'string') return refused([...built.refusals.placed.map(({ message }) => message), ...built.refusals.others]);
      programs.set(level, built);
    }
    for (const level of RATTLE_LEVELS) programs.set(level, await buildRattle(builds, level));
    const runs = await runAll(builds, tools, programs, [1], isInterpreted);
    const difference = differenceOf(new Map([...runs].flatMap(([way, own]) => {
      const run = own.get(1);
      return run === undefined ? [] : [[way, run] as const];
    })));
    if (difference === undefined) return { label, result: 'same', isStopped: [...runs].some(([way, own]) => isStopped(way, own.get(1))) };
    const errors = Object.fromEntries([...runs].map(([way, own]) => [way, own.get(1)?.errors.trim().slice(0, SHOWN_ERRORS) ?? '']));
    return { label, result: 'different', difference, errors };
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}
