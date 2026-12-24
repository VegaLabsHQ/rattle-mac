/* What the programs of AnTT's tests say, and what the list of the tests that macOS can't pass says of it (`antt-skipped.json`). */
import { readdirSync, readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { isObject, readObject } from '../lib/json.ts';

/** What a program of tests has done. */
export interface Results {
  readonly passed: number;
  /** The tests that it leaves out unless it is asked for them */
  readonly ignored: readonly string[];
  /** What the program printed of each test that failed, by the name of the test */
  readonly failed: ReadonlyMap<string, string>;
}

/** A test that uses what macOS doesn't have, and so fails there. It is run all the same. */
export interface ListedTest {
  /** `PACKAGE:PROGRAM TEST` */
  readonly test: string;
  /** What it says when it fails for that reason */
  readonly says: string;
  readonly reason: string;
}

/** A test that AnTT itself leaves out of `cargo test`. */
export interface IgnoredTest {
  readonly test: string;
  readonly reason: string;
}

/** A file whose tests check less on macOS, or nothing, and don't say so. */
export interface ListedFile {
  /** Its path in `antt/` */
  readonly file: string;
  /** What macOS doesn't have, as the file has it */
  readonly uses: string;
  readonly reason: string;
}

/** The list of what isn't tested on macOS. */
export interface Skipped {
  readonly tests: readonly ListedTest[];
  readonly ignored: readonly IgnoredTest[];
  readonly files: readonly ListedFile[];
}

/** What AnTT's tests say if they compare times and another program may have slowed them down. */
const NEEDS_CALM = '[needs a calm machine]';

/** Code that is only compiled, or only run, on Linux. */
const LINUX_ONLY = /cfg!?\((?:all\()?target_os = "linux"(?:, not\(miri\)\))?\)/;

/** What a test opens that only Linux has. */
const LINUX_FILES = /^(?!\s*\/\/).*"\/(?:dev\/full|proc\/)/m;

/** How much of what a test said is in an error. */
const SHOWN_CHARACTERS = 1500;

/** Throws unless a program tells of as many tests as it has counted. */
function requireAll(names: readonly string[], count: number | undefined, what: string): void {
  if (names.length !== count) throw new Error(`a program says that ${count} tests ${what}, and tells of ${names.length}: ${names.join(', ')}`);
}

/** Reads what a program of tests printed. Nothing if it has no result, as a program that doesn't use Rust's own harness. */
export function readResults(output: string): Results | undefined {
  // A test may print the result of a program that it ran itself. The program's own is the last.
  const last = [...output.matchAll(/^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;/gm)].at(-1);
  if (last === undefined) return undefined;
  const [passed = 0, failures, left] = last.slice(1).map(Number);
  const failed = new Map([...output.matchAll(/^---- (\S+)(?: - should panic)? stdout ----\n([^]*?)(?=^---- \S+(?: - should panic)? stdout ----$|^failures:$)/gm)].map(([, name = '', said = '']) => [name, said.trim()]));
  const ignored = [...output.matchAll(/^test (.+?)(?: - should panic)? \.\.\. ignored(?:, .*)?$/gm)].map(([, name = '']) => name);
  requireAll([...failed.keys()], failures, 'failed');
  requireAll(ignored, left, 'were ignored');
  return { passed, ignored, failed };
}

/** The tests that failed because they took too long, which they also do when others use the computer. AnTT's own runner of tests runs them
 * again too, alone (`tools/par-tests/par_tests.py`). */
export function needCalm(failed: ReadonlyMap<string, string>): string[] {
  return [...failed].filter(([, said]) => said.includes(NEEDS_CALM)).map(([name]) => name);
}

/** Compares the tests that failed with the list, and says what is wrong with either. The names are those of the list. */
export function compareFailures(failed: ReadonlyMap<string, string>, listed: readonly ListedTest[]): string[] {
  const reasons = new Map(listed.map(({ test, says }) => [test, says]));
  const problems = [...failed].flatMap(([test, said]) => {
    const says = reasons.get(test);
    if (says !== undefined && said.includes(says)) return [];
    const why = says === undefined ? 'failed' : `failed, but doesn't say ${JSON.stringify(says)} as the list has it`;
    return [`${test} ${why}:\n${said.slice(0, SHOWN_CHARACTERS)}`];
  });
  const passed = listed.filter(({ test }) => !failed.has(test)).map(({ test }) => `${test} is in the list, but it didn't fail`);
  return [...problems, ...passed];
}

/** Compares the tests that AnTT left out with the list, and says what is wrong with either. */
export function compareIgnored(ignored: readonly string[], listed: readonly IgnoredTest[]): string[] {
  const names = new Set(listed.map(({ test }) => test));
  const left = new Set(ignored);
  return [...ignored.filter((test) => !names.has(test)).map((test) => `${test} was ignored, and isn't in the list`), ...[...names].filter((test) => !left.has(test)).map((test) => `${test} is in the list, but it wasn't ignored`)];
}

/** Compares the files of AnTT with the list, and says what is wrong with either. A file with tests that only Linux gets must be in it. So
 * must one that opens a file of Linux, unless it has other code for macOS, or a test of it is in the list since it fails. Each file in the
 * list must still use what macOS doesn't have. */
export function compareFiles(antt: string, { tests, files: listed }: Pick<Skipped, 'tests' | 'files'>): string[] {
  const files = ['crates', 'kernels', 'tools'].flatMap((part) => readdirSync(join(antt, part), { recursive: true, encoding: 'utf8' }).filter((file) => file.endsWith('.rs')).map((file) => join(part, file)));
  const names = new Set(listed.map(({ file }) => file));
  // A test has the name of its file in it: as the program, or as a module.
  const failing = new Set(tests.flatMap(({ test }) => test.split(/[: ]+/)));
  const missing = files.filter((file) => {
    const text = readFileSync(join(antt, file), 'utf8');
    const isTest = file.includes('/tests/');
    const isLess = isTest && LINUX_FILES.test(text) && !text.includes('target_os = "macos"') && !failing.has(basename(file, '.rs'));
    return !names.has(file) && (isLess || ((isTest || text.includes('#[test]')) && LINUX_ONLY.test(text)));
  });
  const left = listed.filter(({ file, uses }) => !files.includes(file) || !readFileSync(join(antt, file), 'utf8').includes(uses));
  return [...missing.map((file) => `${file} has tests that need Linux, and isn't in the list`), ...left.map(({ file, uses }) => `${file} is in the list, but there is no ${JSON.stringify(uses)} in it`)];
}

/** Reads some entries of the list, each with exactly these texts. */
function readEntries<Name extends string>(value: unknown, names: readonly Name[], where: string): Record<Name, string>[] {
  const isEntry = (entry: unknown): entry is Record<Name, string> => isObject(entry) && Object.keys(entry).length === names.length && names.every((name) => typeof entry[name] === 'string' && entry[name] !== '');
  if (!Array.isArray(value) || !value.every(isEntry)) throw new Error(`${where} must be a list of objects with the texts ${names.join(', ')}`);
  return value;
}

/** Reads the list. */
export function readSkipped(file: string): Skipped {
  const { tests, ignored, files } = readObject(file);
  return { tests: readEntries(tests, ['test', 'says', 'reason'], `${file}: tests`), ignored: readEntries(ignored, ['test', 'reason'], `${file}: ignored`), files: readEntries(files, ['file', 'uses', 'reason'], `${file}: files`) };
}
