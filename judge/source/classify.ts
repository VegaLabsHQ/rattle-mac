/* Finds what is known of a difference. `differences.json` has what is known. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { sha256 } from '../../chain/lib/sha256.ts';
import { isObject } from '../lib/json.ts';
import { type Difference, GROUPS, type Group, type Hunk } from './lib/compare.ts';

/** The smallest program that shows a difference, and what it prints. */
export interface Example {
  readonly source: string;
  /** With rustc, for both of its levels unless the next says what the second prints */
  readonly rustc: string;
  readonly rustcRelease: string;
  readonly ours: string;
}

/** Something that is known to differ. */
export interface Entry {
  readonly id: string;
  readonly group: Group;
  /** Where the official documents say it, or `new` */
  readonly known: string;
  readonly what: string;
  /** What code has to do so that both compilers give it the same meaning */
  readonly rule: string;
  readonly example: Example;
  /** The labels of the official programs in the dialect that show it, each with the digest of all lines that differ. Those programs never
   * change, so another digest is another difference. `UNSETTLED` stands for one whose output is another one from run to run */
  readonly programs: Readonly<Record<string, string>>;
  /** How to know it in a case that was made small. The one that `classifyAlone` knows has none */
  readonly signs: Signs | undefined;
}

/** What tells a difference. All of it has to be there. */
export interface Signs {
  /** What the source has */
  readonly source: readonly RegExp[];
  /** What the lines that differ have, those of rustc and then ours */
  readonly expected: RegExp;
  readonly actual: RegExp;
}

function isTextRecord(value: unknown): value is Readonly<Record<string, string>> {
  return isObject(value) && Object.values(value).every((one) => typeof one === 'string');
}

function isTexts(value: unknown): value is readonly string[] {
  return Array.isArray(value) && value.every((one) => typeof one === 'string');
}

/** The entry that `classifyAlone` finds. */
const ERROR_NUMBERS_ID = 'os-error-numbers';

const FILE = join(import.meta.dirname, 'differences.json');

/** Reads what is known. Everything about the file that is wrong is an error. */
export function readEntries(file: string = FILE): Entry[] {
  const all: unknown = JSON.parse(readFileSync(file, 'utf8'));
  if (!Array.isArray(all)) throw new Error(`${file} must have a list`);
  const entries = all.map((value: unknown, index): Entry => {
    const text = (from: unknown, field: string): string => {
      const found = isObject(from) ? from[field] : undefined;
      if (typeof found !== 'string' || found === '') throw new Error(`${file}: the entry ${index} needs a text "${field}"`);
      return found;
    };
    if (!isObject(value)) throw new Error(`${file}: the entry ${index} is no object`);
    const { example, signs, programs = {} } = value;
    if (!isTextRecord(programs)) throw new Error(`${file}: "programs" of the entry ${index} must have a digest for each label`);
    const group = GROUPS.find((one) => one === value['group']);
    // A wrong result of ours is never something to know of. It is a defect.
    if (group === undefined || group === 'ours') throw new Error(`${file}: the entry ${index} has no group that can be known`);
    const source = isObject(signs) ? signs['source'] : undefined;
    const isAlone = value['id'] === ERROR_NUMBERS_ID;
    if (isAlone ? signs !== undefined : !isTexts(source) || source.length === 0) throw new Error(`${file}: the entry ${index} needs a list "source" of what its programs have, unless its lines tell all`);
    return {
      id: text(value, 'id'), group, known: text(value, 'known'), what: text(value, 'what'), rule: text(value, 'rule'),
      example: { source: text(example, 'source'), rustc: text(example, 'rustc'), rustcRelease: text(example, isObject(example) && 'rustcRelease' in example ? 'rustcRelease' : 'rustc'), ours: text(example, 'ours') },
      programs,
      signs: isTexts(source) ? { source: source.map((one) => new RegExp(one, 'm')), expected: new RegExp(text(signs, 'expected')), actual: new RegExp(text(signs, 'actual')) } : undefined,
    };
  });
  const again = entries.find(({ id }, index) => entries.findIndex((other) => other.id === id) !== index);
  if (again !== undefined) throw new Error(`${file} has two entries ${again.id}`);
  return entries;
}

/** A hunk with the smallest program that still shows it. */
export interface Reduced {
  readonly group: Group;
  readonly hunk: Hunk;
  readonly source: string;
}

/** The numbers of macOS for errors, and those that the official library has for the same ones. It is made for Linux, and
 * `runtime/calls.c` translates them. */
const ERROR_NUMBERS: ReadonlyMap<string, string> = new Map([['35', '11'], ['45', '95'], ['62', '40'], ['63', '36'], ['66', '39'], ['69', '122'], ['70', '116'], ['78', '38'], ['84', '75'], ['92', '84']]);

/** Where `io::Error` prints such a number, and where `files.rt` does, which only prints them in an `Err` with a text. */
const ERROR_NUMBER = /(?<=\(os error |\bOs \{ code: |^Err\("(?:[^"\\]|\\.)*?Some\()\d+/g;

/** The number that `files.rt` prints for an error, and what follows the text. For two numbers of Linux it prints only those. */
const PRINTED_ERROR = /^Err\("(?:[^"\\]|\\.)*?Some\((\d+)\)(?:[^"\\]|\\.)*"\)(.*)$/;
const ONLY_NUMBER = /^Err\("(24|40)"\)(.*)$/;

/** Whether a number stands for other errors on the two systems. From 35 on they have nothing in common, and before that all but one. */
const isOfOtherErrors = (number: string): boolean => Number(number) >= 35 || number === '11';

/** Leaves out the text that the system has for an error, wherever it is in a line that has it as `message`. */
function withoutMessage(line: string): string {
  const [, message] = /message: \\"([^"\\]+)\\"/.exec(line) ?? [];
  return message === undefined ? line : line.replaceAll(message, '');
}

/** Whether two lines tell of errors in the way of the two systems: the same error with the number or with the text of each, or an error
 * that a program has made of a number, which is another error on each. */
function haveOwnNumbers(expected: string, actual: string): boolean {
  if (expected !== actual && withoutMessage(expected) === withoutMessage(actual)) return true;
  if (expected.replace(ERROR_NUMBER, (number) => ERROR_NUMBERS.get(number) ?? number) === actual) return expected !== actual;
  const [, own = '', rest] = PRINTED_ERROR.exec(expected) ?? [];
  const [, number, otherRest] = PRINTED_ERROR.exec(actual) ?? ONLY_NUMBER.exec(actual) ?? [];
  if (rest === undefined || rest !== otherRest) return false;
  return (number === own && isOfOtherErrors(own)) || (ONLY_NUMBER.test(actual) && ERROR_NUMBERS.get(own) === number);
}

/** Finds the entry for a hunk whose lines say alone what it is, so that nobody has to look for it in the case. */
export function classifyAlone({ group, hunk: { expected, actual, whole } }: Pick<Reduced, 'group' | 'hunk'>, entries: readonly Entry[]): Entry | undefined {
  if (group !== 'front-end' || whole !== undefined || expected.length === 0 || expected.length !== actual.length) return undefined;
  return expected.every((line, index) => haveOwnNumbers(line, actual[index] ?? '')) ? entries.find(({ id }) => id === ERROR_NUMBERS_ID) : undefined;
}

/** Finds the entry for a difference. */
export function classify({ group, hunk, source }: Reduced, entries: readonly Entry[]): Entry | undefined {
  return entries.find((entry) => entry.group === group && entry.signs?.source.every((sign) => sign.test(source)) === true && hasLines(entry, hunk));
}

/** What an entry has for an official program in place of a digest if rustc's executable doesn't always write the same. */
export const UNSETTLED = 'unsettled';

/** A short digest of a difference, by which an entry knows that of an official program. */
export function digestOf({ group, hunks }: Difference): string {
  return sha256(JSON.stringify([group, hunks])).slice(0, 12);
}

/** Whether the lines of a hunk are such as an entry has. */
function hasLines({ signs }: Entry, { expected, actual, whole }: Hunk): boolean {
  return signs !== undefined && whole === undefined && signs.expected.test(expected.join('\n')) && signs.actual.test(actual.join('\n'));
}
