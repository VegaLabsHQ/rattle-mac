/* What the programs of the official generator do when the official compiler has compiled them, on an x86-64 computer. The official
 * interpreter says it too, but here that was compiled by the translator that is judged, so a fault could be in both. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { hash } from 'node:crypto';

/** The answers for the seeds from 1 on. Each has the first bytes of the SHA-256 of the output, and then the exit status. */
export const ANSWERS = join(import.meta.dirname, '../answers.bin');

const HASH_BYTES = 8;
const ANSWER_BYTES = HASH_BYTES + 1;

/** The size of what a program prints at once. */
const RECORD = 16;

/** Splits what is expected of a program of the generator, which writes only whole records, into its output and its exit status. */
function split(expected: Buffer): readonly [output: Buffer, status: number] {
  const end = Math.floor(expected.length / RECORD) * RECORD;
  const status = /^(\d{1,3})\n$/.exec(expected.toString('latin1', end))?.[1];
  if (status === undefined) throw new Error('a program is expected to write something else than records');
  return [expected.subarray(0, end), Number(status)];
}

/** Writes an answer as the file has it. */
export function answerOf(expected: Buffer): Buffer {
  const [output, status] = split(expected);
  return Buffer.concat([hash('sha256', output, 'buffer').subarray(0, HASH_BYTES), Buffer.of(status)]);
}

/** Reads a file of answers. */
export function readAnswers(file: string = ANSWERS): Buffer {
  const answers = readFileSync(file);
  if (answers.length % ANSWER_BYTES !== 0) throw new Error(`${file} doesn't have whole answers`);
  return answers;
}

/** How many seeds have an answer. */
export function countAnswers(answers: Buffer): number {
  return answers.length / ANSWER_BYTES;
}

/** Tells whether the official compiler gives the same for a seed. Gives nothing if there is no answer for that. */
export function agrees(answers: Buffer, seed: number, expected: Buffer): boolean | undefined {
  const at = (seed - 1) * ANSWER_BYTES;
  const answer = answers.subarray(at, at + ANSWER_BYTES);
  return at < 0 || answer.length === 0 ? undefined : answer.equals(answerOf(expected));
}
