/* The programs that the official tests write, as MIR, and where they are kept.
 *
 * What a test writes depends only on the official source and our patches. So `programs.json` has the hash of each program, and a file
 * with that hash is the right one, whoever wrote it. That is why the tests aren't built again whenever the translator changes. */
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { type Limits, inParallel, runMeasured } from '../../../chain/lib/measure.ts';
import { sha256 } from '../../../chain/lib/sha256.ts';
import { readPins } from '../../../pins/pins.ts';
import { isObject, readObject } from '../../lib/json.ts';
import { ensureTools } from '../../mir/lib/tools.ts';
import { ALIGNMENT, ALIGNMENT_FILE } from './alignment.ts';
import { BACKEND, executableId, type OfficialTest } from './tests.ts';
import { buildWriters, changesOf, PATCHES } from './writers.ts';

/** The hash of the MIR of each executable, by the folder of its test and its name. `ALIGNMENT` is there too. */
export type Programs = ReadonlyMap<string, string>;

/** What `programs.json` has. */
export interface Pinned {
  /** The hash of all that decides what the programs are */
  readonly sources: string;
  readonly programs: Programs;
}

export const PROGRAMS_FILE = join(import.meta.dirname, '../programs.json');

const FORMAT = 1;

/** Each file here is named by its hash. */
const STORE = join(homedir(), '.cache/vega/vectors');

/** What a program's MIR starts with, as `translate/src/file/program.rs` reads it, and where it says how many functions it has. The
 * second also has the id of `main` before that. */
export const MAGICS: ReadonlyMap<string, number> = new Map([['VRTMIR01', 8], ['VRTMIR02', 16]]);
export const MAGIC_BYTES = 8;

/** What one test may take. The largest needs a fifth of the time. */
const TEST_LIMITS: Limits = { seconds: 900, bytes: 4 * 2 ** 30 };

/** The hash of all that decides what the programs are, as it is now. */
export function sourcesHash(): string {
  const { official, compiler } = readPins();
  const changes = PATCHES.map((file) => sha256(changesOf(readFileSync(file, 'utf8'))));
  return sha256([official.tree, compiler.sha256, ...changes, sha256(readFileSync(ALIGNMENT_FILE))].join('\n'));
}

/** Reads the hashes. */
export function readPinned(file: string = PROGRAMS_FILE): Pinned {
  const { format, sources, programs } = readObject(file);
  const isHash = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);
  if (format !== FORMAT || !isHash(sources) || !isObject(programs)) throw new Error(`${file} doesn't have the format ${FORMAT}`);
  const entries = Object.entries(programs).map(([id, hash]): [string, string] => {
    if (!isHash(hash)) throw new Error(`${file} has no hash for ${id}`);
    return [id, hash];
  });
  return { sources, programs: new Map(entries) };
}

/** Writes the hashes, in the order of the names. */
export function writePinned({ sources, programs }: Pinned, file: string = PROGRAMS_FILE): void {
  const sorted = [...programs].toSorted(([a], [b]) => (a < b ? -1 : 1));
  writeFileSync(file, `${JSON.stringify({ format: FORMAT, sources, programs: Object.fromEntries(sorted) }, null, 2)}\n`);
}

/** Says how some hashes differ from those that are expected, a line for each. */
export function comparePrograms(expected: Programs, found: Programs): string[] {
  const ids = [...new Set([...expected.keys(), ...found.keys()])].toSorted();
  return ids.flatMap((id) => {
    const [wanted, own] = [expected.get(id), found.get(id)];
    if (wanted === own) return [];
    if (wanted === undefined) return [`${id} is new`];
    return [own === undefined ? `nothing wrote ${id}` : `${id} is another program`];
  });
}

/** Where a program with this hash is kept. */
function storedFile(hash: string): string {
  return join(STORE, hash);
}

/** Gives the file of a program, or nothing if it isn't kept or was changed. */
export function findStored(hash: string, folder: string = STORE): string | undefined {
  const file = join(folder, hash);
  return existsSync(file) && sha256(readFileSync(file)) === hash ? file : undefined;
}

/** Keeps a program, and gives its hash. */
function store(file: string): string {
  const hash = sha256(readFileSync(file));
  if (findStored(hash) !== undefined) return hash;
  mkdirSync(STORE, { recursive: true });
  const partial = `${storedFile(hash)}.partial-${process.pid}`;
  copyFileSync(file, partial);
  renameSync(partial, storedFile(hash));
  return hash;
}

/** Whether a test has written a program's MIR to a file, and not nothing or an executable. */
function isMir(file: string): boolean {
  return existsSync(file) && MAGICS.has(readFileSync(file).toString('latin1', 0, MAGIC_BYTES));
}

/** Runs all tests and keeps what they write. An executable without MIR isn't in the result. */
async function runTests(tests: readonly OfficialTest[], writers: string, rattle: string, work: string, jobs: number): Promise<Programs> {
  const folder = mkdtempSync(join(work, 'written-'));
  try {
    const all = await inParallel(tests, jobs, async (test): Promise<[string, string][]> => {
      const name = test.label.slice(test.label.lastIndexOf(':') + 1);
      const [program, out] = [join(folder, name), join(folder, `${name}-files`)];
      symlinkSync(writers, program);
      mkdirSync(out);
      // It reads its samples, and those of the library, by paths from its own folder.
      await runMeasured(program, [out], { cwd: join(rattle, BACKEND, test.id), limits: TEST_LIMITS, isQuiet: true });
      const files = test.expected.map(({ name: own }) => [executableId(test, own), join(out, own)] as const);
      const programs = files.filter(([, file]) => isMir(file)).map(([id, file]): [string, string] => [id, store(file)]);
      rmSync(out, { recursive: true });
      return programs;
    });
    return new Map(all.flat());
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Builds all tests, runs them and keeps what they write, and the MIR of `alignment.rs`. Everything else goes to a folder, which it empties
 * first. */
export async function writeAll(tests: readonly OfficialTest[], rattle: string, folder: string, jobs: number): Promise<Programs> {
  await ensureTools();
  const { program, alignment } = await buildWriters(tests, folder);
  const programs = await runTests(tests, program, rattle, folder, jobs);
  return new Map([...programs, [ALIGNMENT, store(alignment)]]);
}
