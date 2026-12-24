/* The records that the programs of the table print. Each has two numbers of 8 bytes: which cases it is about, and a hash of all
 * their results. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Tier } from '../../lib/items.ts';

/** The parts of a row's cases, in the order of their numbers. `rows/src/program.rt` says what they are. */
export const PARTS = ['Edges', 'Whole', 'First', 'Rest', 'Cross', 'Sweep', 'All'] as const;
export type Part = (typeof PARTS)[number];

/** Those for which the interpreter says of each case what it gives. It is too slow for the others. */
export const INTERPRETED: readonly Part[] = ['Edges', 'Whole', 'First', 'Rest'];

/** Which cases a tier has. */
export const TIER_PARTS: Readonly<Record<Tier, readonly Part[]>> = {
  quick: ['Edges'],
  change: ['Edges', 'Whole', 'First', 'Sweep'],
  adoption: PARTS,
};

/** The cases for the rows with floats alone. */
export const FLOAT_PARTS: readonly Part[] = ['Edges', 'First', 'Rest', 'Cross', 'Sweep'];

/** Hashes by the number of the record. */
export type Records = ReadonlyMap<bigint, bigint>;

const RECORD_BYTES = 16;
const WORD_BYTES = 8;

/** Reads all pairs of numbers. */
export function readPairs(bytes: Buffer): (readonly [bigint, bigint])[] {
  if (bytes.length % RECORD_BYTES !== 0) throw new Error('the records are cut off');
  return Array.from({ length: bytes.length / RECORD_BYTES }, (_, index) => [bytes.readBigUInt64LE(index * RECORD_BYTES), bytes.readBigUInt64LE(index * RECORD_BYTES + WORD_BYTES)] as const);
}

export function readRecords(bytes: Buffer): Records {
  return new Map(readPairs(bytes));
}

/** Which cases a record is about. */
export interface Place {
  readonly row: number;
  readonly part: Part;
  readonly chunk: number;
}

export function placeOf(record: bigint): Place {
  const part = PARTS[Number((record >> 16n) & 0xffffn)];
  if (part === undefined) throw new Error(`there is no part for the record ${record}`);
  return { row: Number(record >> 32n), part, chunk: Number(record & 0xffffn) };
}

/** What the official compiler makes of the table on an x86-64 computer: the fingerprint of the table, the first 8 bytes of the
 * compiler's SHA-256, and then the records of all parts. `hosted/answers.py` writes it. */
export const ANSWERS = join(import.meta.dirname, '../answers.bin');

/** Reads the answers. They must be for the table with this fingerprint, and from the compiler with this SHA-256. */
export function readAnswers(fingerprint: string, compiler: string, file: string = ANSWERS): Records {
  const bytes = readFileSync(file);
  const table = bytes.readBigUInt64LE(0).toString(16).padStart(2 * WORD_BYTES, '0');
  const own = bytes.toString('hex', WORD_BYTES, 2 * WORD_BYTES);
  const advice = 'judge/ops/README.md says how to get new ones';
  if (table !== fingerprint) throw new Error(`${file} has the answers for the table ${table}, and the table here is ${fingerprint}. ${advice}`);
  if (own !== compiler.slice(0, 2 * WORD_BYTES)) throw new Error(`${file} has the answers of the compiler ${own}, and pins/pins.json has ${compiler}. ${advice}`);
  return readRecords(bytes.subarray(2 * WORD_BYTES));
}
