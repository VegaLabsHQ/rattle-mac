/* The official tests that compile programs and say what those have to do, and what they say. */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join, relative } from 'node:path';

/** What an executable has to do. */
export interface Expected {
  /** The name of the file that the test writes */
  readonly name: string;
  readonly output: Buffer;
  /** Its exit status as a shell gives it */
  readonly status: number;
  /** What it reads, if that isn't nothing */
  readonly input: Buffer | undefined;
}

/** An official test that writes executables to the folder that its argument names. */
export interface OfficialTest {
  /** Its folder, from `BACKEND` on */
  readonly id: string;
  /** Its Bazel label without the leading slashes. What follows the colon is the name of its crate. */
  readonly label: string;
  readonly expected: readonly Expected[];
}

/** The part of the official source with these tests, from the official `rattle/`. */
export const BACKEND = 'compiler/backend';

/** The folder of a test with what each executable has to do: `NAME.stdout`, and maybe `NAME.stdin` and `NAME.status`. */
const RUNS = 'runs';

/** How a shell counts the exit code of a program that a signal ended. */
const SIGNAL_STATUS = 128;

/** Lists the files below a folder that end like this. */
function filesBelow(folder: string, ending: string): string[] {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(ending))
    .map((entry) => join(entry.parentPath, entry.name));
}

/** Reads how an executable ends: 0 without a file, or else its status or minus the number of a signal. */
function readStatus(file: string): number {
  if (!existsSync(file)) return 0;
  const text = readFileSync(file, 'utf8').trim();
  const number = Number(text);
  if (!/^-?\d+$/.test(text) || number > 255) throw new Error(`${file} has no exit status`);
  return number < 0 ? SIGNAL_STATUS - number : number;
}

/** Reads what the executable has to do that a `.stdout` file is for. */
function readExpected(file: string): Expected {
  const own = file.replace(/\.stdout$/, '');
  return {
    name: basename(own),
    output: readFileSync(file),
    status: readStatus(`${own}.status`),
    input: existsSync(`${own}.stdin`) ? readFileSync(`${own}.stdin`) : undefined,
  };
}

/** The name of the only program that a build file has. */
function targetOf(folder: string): string {
  const file = join(folder, 'BUILD.bazel');
  const [name, another] = [...readFileSync(file, 'utf8').matchAll(/^ {4}name = "(\w+)",$/gm)].map((match) => match[1]);
  if (name === undefined || another !== undefined) throw new Error(`${file} doesn't have one target`);
  return name;
}

/** Finds all these tests in the official `rattle/`, by what they say of their executables. No list of them is kept here. */
export function findTests(rattle: string): OfficialTest[] {
  const backend = join(rattle, BACKEND);
  const files = filesBelow(backend, '.stdout').filter((file) => basename(dirname(file)) === RUNS);
  const byFolder = Map.groupBy(files, (file) => dirname(dirname(file)));
  const tests = [...byFolder].map(([folder, own]) => ({
    id: relative(backend, folder),
    label: `${relative(rattle, folder)}:${targetOf(folder)}`,
    expected: own.toSorted().map(readExpected),
  }));
  return tests.toSorted((a, b) => (a.id < b.id ? -1 : 1));
}

/** How the parts of this judge name an executable. */
export function executableId(test: Pick<OfficialTest, 'id'>, name: string): string {
  return `${test.id}/${name}`;
}

/** How many executables some tests write. */
export function countExecutables(tests: readonly OfficialTest[]): number {
  return tests.reduce((sum, { expected }) => sum + expected.length, 0);
}
