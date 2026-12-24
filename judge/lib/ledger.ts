/* The record of defects: one file `judge/ledger/<number>.json` for each. A defect is closed only with its root cause, its class and
 * the test that finds it, so that it is understood and can't come back unseen. */
import { existsSync, mkdirSync, readdirSync, renameSync, writeFileSync } from 'node:fs';
import { join, posix } from 'node:path';
import { type JsonObject, readObject } from './json.ts';

/** What is known of a defect. The texts that aren't known yet are null. */
export interface Defect {
  /** What makes the random program that showed it, if one did. */
  readonly seed: string | null;
  /** The smallest program that shows it. */
  readonly program: string | null;
  /** Why it happened: "A, so B, so C". */
  readonly rootCause: string | null;
  /** The kind of the root cause, in words with hyphens, such as `sign-extension`. */
  readonly class: string | null;
  /** The file that had the defect. */
  readonly component: string;
  /** The item or the task that found it. */
  readonly foundBy: string;
  /** The commit that fixed it. */
  readonly fix: string | null;
  /** The test that fails without the fix: a file, and after `::` the name of the test in it. */
  readonly test: string | null;
  /** 1 is a result that is silently wrong, or damaged memory. 2 is a build or a program that stops. 3 is all else. */
  readonly severity: Severity;
  readonly state: 'open' | 'closed';
}

type Severity = 1 | 2 | 3;

/** A defect and the number of its file. */
export interface Entry {
  readonly number: number;
  readonly defect: Defect;
}

/** What is given when a defect is closed. The rest stays. */
export type Closing = Readonly<Partial<Pick<Defect, 'rootCause' | 'class' | 'test' | 'fix' | 'program' | 'component'>>>;

const FIELDS: readonly (keyof Defect)[] = ['seed', 'program', 'rootCause', 'class', 'component', 'foundBy', 'fix', 'test', 'severity', 'state'];
/** What a defect can't be closed without. */
const NEEDED = ['rootCause', 'class', 'test'] as const;
/** So many silent defects of one class in one file mean that the file wasn't written from the official semantics. */
const REWRITE_AT = 2;
const SILENT = 1;

function folderOf(repository: string): string {
  return join(repository, 'judge/ledger');
}

/** Checks a defect. The name says which one it is in an error. */
function checkDefect(name: string, raw: JsonObject): Defect {
  const fail = (rule: string): never => {
    throw new Error(`${name}: ${rule}`);
  };
  const optional = (field: keyof Defect): string | null => {
    const value = raw[field];
    if (value === null) return null;
    return typeof value === 'string' && value.trim() !== '' ? value : fail(`"${field}" must be null or a text that is not empty`);
  };
  const needed = (field: keyof Defect): string => optional(field) ?? fail(`"${field}" is needed`);
  for (const field of Object.keys(raw)) if (!FIELDS.some((one) => one === field)) fail(`"${field}" is no field of a defect`);
  const { severity, state } = raw;
  if (severity !== 1 && severity !== 2 && severity !== 3) return fail('"severity" must be 1, 2 or 3');
  if (state !== 'open' && state !== 'closed') return fail('"state" must be open or closed');
  const defect: Defect = {
    seed: optional('seed'),
    program: optional('program'),
    rootCause: optional('rootCause'),
    class: optional('class'),
    component: needed('component'),
    foundBy: needed('foundBy'),
    fix: optional('fix'),
    test: optional('test'),
    severity,
    state,
  };
  if (defect.seed === null && defect.program === null) fail('"seed" or "program" is needed, so that it can be seen again');
  // Defects are compared by these two, so each has one way to write it.
  if (defect.class !== null && !/^[a-z0-9]+(-[a-z0-9]+)*$/.test(defect.class)) fail('"class" must be words of small letters with hyphens');
  if (defect.component !== posix.normalize(defect.component) || /^(\/|\.\.)/.test(defect.component)) fail('"component" must be the path of a file from the root of the repository');
  const missing = state === 'closed' ? NEEDED.filter((field) => defect[field] === null) : [];
  if (missing.length > 0) fail(`it can't be closed without ${missing.join(', ')}`);
  return defect;
}

/** Reads all defects, by their numbers. */
export function readLedger(repository: string): Entry[] {
  const folder = folderOf(repository);
  if (!existsSync(folder)) return [];
  const entries = readdirSync(folder).filter((name) => name.endsWith('.json')).map((name) => {
    const number = Number(/^([1-9]\d*)\.json$/.exec(name)?.[1]);
    if (Number.isNaN(number)) throw new Error(`judge/ledger/${name} must have a number as its name`);
    return { number, defect: checkDefect(`judge/ledger/${name}`, readObject(join(folder, name))) };
  });
  return entries.toSorted((a, b) => a.number - b.number);
}

function mustExist(repository: string, field: string, file: string): void {
  if (!existsSync(join(repository, file))) throw new Error(`"${field}" names a file that isn't there: ${file}`);
}

function write(repository: string, { number, defect }: Entry, flag: 'w' | 'wx'): void {
  const file = join(folderOf(repository), `${number}.json`);
  const text = `${JSON.stringify(checkDefect(`judge/ledger/${number}.json`, { ...defect }), null, 2)}\n`;
  if (flag === 'wx') return writeFileSync(file, text, { flag });
  writeFileSync(`${file}.partial`, text);
  renameSync(`${file}.partial`, file);
}

/** Records a new defect and gives its number. */
export function openDefect(repository: string, known: Omit<Defect, 'state'>): number {
  mkdirSync(folderOf(repository), { recursive: true });
  mustExist(repository, 'component', known.component);
  const number = (readLedger(repository).at(-1)?.number ?? 0) + 1;
  write(repository, { number, defect: { ...known, state: 'open' } }, 'wx');
  return number;
}

/** Closes a defect with what is known now. Throws, and changes nothing, if something that it needs is missing. */
export function closeDefect(repository: string, number: number, closing: Closing): void {
  const entry = readLedger(repository).find((one) => one.number === number);
  if (entry === undefined) throw new Error(`there is no defect ${number}`);
  if (entry.defect.state === 'closed') throw new Error(`the defect ${number} is closed already`);
  const defect = { ...entry.defect, ...closing, state: 'closed' } as const;
  checkDefect(`the defect ${number}`, defect);
  mustExist(repository, 'component', defect.component);
  mustExist(repository, 'test', defect.test?.split('::')[0] ?? '');
  write(repository, { number, defect }, 'w');
}

/** The files that must be written again, since the same kind of silent defect was in them more than once. */
export function filesToRewrite(entries: readonly Entry[]): string[] {
  const groups = Map.groupBy(
    entries.filter(({ defect }) => defect.severity === SILENT && defect.class !== null),
    ({ defect }) => `${defect.component} ${defect.class}`,
  );
  return [...groups.values()].flatMap((group) => {
    const [first] = group;
    if (first === undefined || group.length < REWRITE_AT) return [];
    const numbers = group.map(({ number }) => number).join(', ');
    return [`${first.defect.component} must be written again from the official semantics. It had ${group.length} silent defects of the class ${first.defect.class}: ${numbers}`];
  });
}
