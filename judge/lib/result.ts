/* The result of an item or of a batch: how a program gives it, and how it is read. */
import { closeSync, fstatSync, openSync, readSync } from 'node:fs';
import { isObject } from './json.ts';
import type { Ended } from './process.ts';

/** How often something was done, by its name. */
export type Counts = Readonly<Record<string, number>>;

/** What came out. All but a pass have a reason. */
export type Outcome =
  | { readonly result: 'pass'; readonly counts: Counts }
  | { readonly result: 'fail' | 'not-run'; readonly reason: string; readonly counts: Counts };

/** How much of the end of an output is read. A result is one line. */
const END_BYTES = 1 << 20;

/** A failure without counts. */
export function failure(reason: string): Outcome {
  return { result: 'fail', reason, counts: {} };
}

function isCounts(value: unknown): value is Counts {
  return isObject(value) && Object.values(value).every((count) => typeof count === 'number' && Number.isFinite(count) && count >= 0);
}

/** Checks a result. One that says nothing of what was done, or why it wasn't, is a failure. */
export function checkOutcome(value: unknown): Outcome {
  if (!isObject(value)) return failure('the last line of the output is no result');
  const { result, reason, counts = {} } = value;
  if (!isCounts(counts)) return failure('the counts of the result are not numbers');
  if (result === 'pass') return Object.values(counts).some((count) => count > 0) ? { result, counts } : { result: 'fail', reason: 'it passed without a count of what it did', counts };
  if (result !== 'fail' && result !== 'not-run') return failure('the last line of the output is no result');
  if (typeof reason === 'string' && reason.trim() !== '') return { result, reason, counts };
  return { result: 'fail', reason: result === 'fail' ? 'it failed without a reason' : 'it did not run and gave no reason', counts };
}

/** The most of an error that a reason has, in characters and in lines. */
const MOST_SAID = 2000;
const MOST_LINES = 200;

/** The start of a line that says what went wrong, as `node`, `cargo`, `git` and the guard write it. */
const ERROR = /^(?:\w*Error|error|fatal|guard)\b/;
/** The start of a line that says where in the source Node was. It comes after the error. */
const PLACE = /^ {4}at /;

/** The last lines of a file. */
export function lastLines(file: string, count: number): string[] {
  const descriptor = openSync(file, 'r');
  try {
    const { size } = fstatSync(descriptor);
    const end = Buffer.alloc(Math.min(size, END_BYTES));
    const read = readSync(descriptor, end, 0, end.length, size - end.length);
    return end.toString('utf8', 0, read).trimEnd().split('\n').slice(-count);
  } finally {
    closeSync(descriptor);
  }
}

/** A result, and whether the program itself gave it. If not, something ended the program before it knew. */
export interface Reading {
  readonly outcome: Outcome;
  readonly isGiven: boolean;
}

function withoutResult(reason: string): Reading {
  return { outcome: failure(reason), isGiven: false };
}

/** What a program wrote to its standard error of what ended it, or nothing. */
function errorOf(errors: string): string {
  const lines = lastLines(errors, MOST_LINES);
  const start = lines.findIndex((line) => ERROR.test(line));
  const place = lines.findIndex((line, index) => index > start && PLACE.test(line));
  const said = (start === -1 ? lines.slice(-1) : lines.slice(start, place === -1 ? undefined : place)).join('\n').trim();
  return said.length <= MOST_SAID ? said : `${said.slice(0, MOST_SAID / 2)} [...] ${said.slice(-MOST_SAID / 2)}`;
}

/** Reads the result that a program wrote as the last line of its output. The way in which it ended must agree. If there is none, the
 * reason has what the program wrote to its standard error, since the files of a batch may be gone when someone looks. */
export function readOutcome({ status, isOverLimit, isOverMemory, seconds, groupBytes }: Ended, output: string, errors: string): Reading {
  if (isOverLimit) return withoutResult(`it took longer than its limit and was ended after ${Math.round(seconds)} s`);
  if (isOverMemory) return withoutResult(`it took more memory than its limit and was ended at ${(groupBytes / 1e9).toFixed(1)} GB`);
  let last: unknown;
  try {
    last = JSON.parse(lastLines(output, 1)[0] ?? '');
  } catch {
    // Any program may write a last line that is no JSON. `checkOutcome` says so.
  }
  const given = isObject(last) ? last['result'] : undefined;
  if (status === 0 || given === 'fail') return { outcome: checkOutcome(last), isGiven: typeof given === 'string' };
  const ending = status === null ? 'a signal ended it' : `it ended with exit code ${status}`;
  if (typeof given === 'string') return withoutResult(`${ending}, though its result is ${given}`);
  const said = errorOf(errors);
  return withoutResult(`${said === '' ? '' : `it wrote ${JSON.stringify(said)}, and then `}${ending} and gave no result`);
}

/** Writes the result of this process as the last line of its output. */
export function giveOutcome(outcome: Outcome): void {
  console.log(JSON.stringify(outcome));
  process.exitCode = outcome.result === 'fail' ? 1 : 0;
}
