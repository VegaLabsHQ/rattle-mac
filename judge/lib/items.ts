/* The items that the judge runs. Each is a folder of `judge/` with an `item.json`, so that no two units change one list. */
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, readdirSync, readFileSync, readlinkSync } from 'node:fs';
import { join } from 'node:path';
import { run, runText } from '../../chain/lib/run.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { isObject, readObject } from './json.ts';

/** How much is checked: while editing, before a push of code, and before others get to use a release. */
export const TIERS = ['quick', 'change', 'adoption'] as const;
export type Tier = (typeof TIERS)[number];

/** How an item shares the computer. `heavy` takes more than 5 GB, `background` takes days and pauses for others, and `quiet` measures
 * time and so needs a computer that does nothing else. */
export type Sharing = 'light' | 'heavy' | 'background' | 'quiet';

/** One item. */
export interface Item {
  /** The name of its folder. */
  readonly id: string;
  readonly command: readonly string[];
  /** What follows the command in each tier. The item isn't in the others. */
  readonly tiers: Readonly<Partial<Record<Tier, readonly string[]>>>;
  /** The most seconds that it may take. Nothing for `background`, where each batch has a limit. */
  readonly seconds: number | undefined;
  readonly sharing: Sharing;
  /** The memory that must be there before it starts, in bytes. */
  readonly bytes: number;
  /** The files and, with a `/` at the end, the folders that its result depends on. */
  readonly inputs: readonly string[];
}

const FIELDS = new Set(['id', 'command', 'tiers', 'seconds', 'heavy', 'background', 'quiet', 'gigabytes', 'inputs']);
const SHARINGS = ['heavy', 'background', 'quiet'] as const;

/** The memory that an item needs if it doesn't say so, in GB. */
const LIGHT_GIGABYTES = 4;
/** What makes an item heavy. */
const HEAVY_GIGABYTES = 5;
/** Eleven days. A timer can't wait for more than twice that. */
const MOST_SECONDS = 1_000_000;

/** What every result depends on, where a repository has it. */
const COMMON_INPUTS = ['chain/lib/', 'judge/lib/', 'pins/pins.json', 'rust-toolchain.toml'];

function isTexts(value: unknown): value is readonly string[] {
  return Array.isArray(value) && value.every((one) => typeof one === 'string' && one !== '');
}

function isPositive(value: unknown, most: number): value is number {
  return typeof value === 'number' && value > 0 && value <= most;
}

/** Reads one item. Everything about it that is wrong is an error with the name of the file. */
function readItem(folder: string, id: string): Item {
  const file = join(folder, id, 'item.json');
  const check: (isRight: boolean, rule: string) => asserts isRight = (isRight, rule) => {
    if (!isRight) throw new Error(`${file}: ${rule}`);
  };
  const raw = readObject(file);
  const { command, tiers, seconds, gigabytes, inputs } = raw;
  for (const field of Object.keys(raw)) check(FIELDS.has(field), `"${field}" is no field of an item`);
  check(raw['id'] === id, `"id" must be the name of the folder, ${id}`);
  check(isTexts(command) && command.length > 0, '"command" must be a list of texts');
  check(isTexts(inputs) && inputs.length > 0, '"inputs" must be a list of files and folders');
  check(isObject(tiers) && Object.keys(tiers).length > 0, '"tiers" must have the arguments of at least one tier');
  const own: Partial<Record<Tier, readonly string[]>> = {};
  for (const [name, texts] of Object.entries(tiers)) {
    const tier = TIERS.find((one) => one === name);
    check(tier !== undefined && isTexts(texts), `"tiers" must have lists of texts, for ${TIERS.join(', ')}`);
    own[tier] = texts;
  }
  for (const name of SHARINGS) check(raw[name] === undefined || typeof raw[name] === 'boolean', `"${name}" must be true or false`);
  const [sharing = 'light', another] = SHARINGS.filter((name) => raw[name] === true);
  check(another === undefined, `it can't be both ${sharing} and ${another}`);
  const isByHand = sharing === 'background' || sharing === 'quiet';
  check(!isByHand || (own.quick === undefined && own.change === undefined), `a ${sharing} item can only be in the tier adoption`);
  check(gigabytes === undefined || isPositive(gigabytes, Number.MAX_VALUE), '"gigabytes" must be a number above 0');
  check(sharing !== 'heavy' || (gigabytes !== undefined && gigabytes > HEAVY_GIGABYTES), `a heavy item must say in "gigabytes" how much memory it needs, which is more than ${HEAVY_GIGABYTES}`);
  check(sharing === 'heavy' || gigabytes === undefined || gigabytes <= HEAVY_GIGABYTES, `an item that needs more than ${HEAVY_GIGABYTES} GB must be heavy`);
  check(sharing !== 'background' || seconds === undefined, 'a background item has no "seconds", since each of its batches has a limit');
  check(sharing === 'background' || isPositive(seconds, MOST_SECONDS), `"seconds" must be a number above 0 and up to ${MOST_SECONDS}`);
  return { id, command, tiers: own, seconds: typeof seconds === 'number' ? seconds : undefined, sharing, bytes: (gigabytes ?? LIGHT_GIGABYTES) * 1e9, inputs };
}

/** Reads all items of a repository. */
export function readItems(repository: string): Item[] {
  const folder = join(repository, 'judge');
  const names = readdirSync(folder).filter((name) => existsSync(join(folder, name, 'item.json')));
  return names.toSorted().map((id) => readItem(folder, id));
}

/** Whether a file is one of these inputs or in one of them. */
export function isInput(inputs: readonly string[], file: string): boolean {
  return inputs.some((input) => input === './' || (input.endsWith('/') ? file.startsWith(input) : file === input));
}

/** The files of a repository that git has or would add, as they are now on the disk. */
export function repositoryFiles(repository: string): string[] {
  const names = run('git', ['-C', repository, 'ls-files', '-z', '--cached', '--others', '--exclude-standard', '--deduplicate']).toString().split('\0');
  return names.filter((name) => name !== '' && lstatSync(join(repository, name), { throwIfNoEntry: false }) !== undefined);
}

/** What a file has: its text or where it links to, and whether it can be run. */
function fileText(path: string): string {
  const status = lstatSync(path);
  if (status.isSymbolicLink()) return `link ${sha256(Buffer.from(readlinkSync(path)))}`;
  // Another repository inside this one is a folder here.
  if (!status.isFile()) throw new Error(`${path} is neither a file nor a link`);
  return `${(status.mode & 0o111) === 0 ? 'file' : 'program'} ${sha256(readFileSync(path))}`;
}

/** The versions of the tools that aren't pinned by a file of the repository. */
export function toolVersions(repository: string): string {
  // `cargo` picks the compiler by the folder that it runs in.
  const rustc = runText('/bin/sh', ['-c', 'cd "$1" && rustc -vV', 'sh', repository]);
  return [`node ${process.version}`, `macOS ${runText('/usr/bin/sw_vers', ['-buildVersion'])}`, rustc].join('\n');
}

/** The hash of these files and folders of a repository. Each has to be there. */
export function hashInputs(repository: string, inputs: readonly string[]): string {
  const files = repositoryFiles(repository);
  const missing = inputs.find((input) => !files.some((file) => isInput([input], file)));
  if (missing !== undefined) throw new Error(`there is no file for the input ${missing}`);
  return hashFiles(repository, files.filter((file) => isInput(inputs, file)), '');
}

/** The hash of some text and then of these files. */
function hashFiles(repository: string, files: readonly string[], text: string): string {
  const hash = createHash('sha256').update(text);
  for (const file of files.toSorted()) hash.update(`\n${JSON.stringify(file)} ${fileText(join(repository, file))}`);
  return hash.digest('hex');
}

/** The hash of all that the result of an item depends on. */
export function itemKey(repository: string, item: Item, tier: Tier, tools: string): string {
  const files = repositoryFiles(repository);
  for (const input of item.inputs) {
    if (!files.some((file) => isInput([input], file))) throw new Error(`judge/${item.id}/item.json: there is no file for the input ${input}`);
  }
  const inputs = [...COMMON_INPUTS, `judge/${item.id}/`, ...item.inputs];
  return hashFiles(repository, files.filter((one) => isInput(inputs, one)), JSON.stringify([item.command, item.tiers[tier], tools]));
}
