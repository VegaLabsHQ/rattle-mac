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

/** Reads the result that a program wrote as the last line of its output. The way in which it ended must agree. */
export function readOutcome({ status, isOverLimit, seconds }: Ended, output: string): Reading {
  if (isOverLimit) return withoutResult(`it took longer than its limit and was ended after ${Math.round(seconds)} s`);
  let last: unknown;
  try {
    last = JSON.parse(lastLines(output, 1)[0] ?? '');
  } catch {
    // Any program may write a last line that is no JSON. `checkOutcome` says so.
  }
  const given = isObject(last) ? last['result'] : undefined;
  if (status === 0 || given === 'fail') return { outcome: checkOutcome(last), isGiven: typeof given === 'string' };
  const ending = status === null ? 'a signal ended it' : `it ended with exit code ${status}`;
  return withoutResult(typeof given === 'string' ? `${ending}, though its result is ${given}` : `${ending} and gave no result`);
}

/** Writes the result of this process as the last line of its output. */
export function giveOutcome(outcome: Outcome): void {
  console.log(JSON.stringify(outcome));
  process.exitCode = outcome.result === 'fail' ? 1 : 0;
}
