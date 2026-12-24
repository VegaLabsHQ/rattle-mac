import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { countInstructions } from '../ops/lib/fused.ts';
import { withoutVariants } from '../ops/lib/planted.ts';
import { ANSWERS, INTERPRETED, PARTS, placeOf, readAnswers, readRecords, TIER_PARTS } from '../ops/lib/records.ts';
import { compareRecords, examineRuns, groupsOf, missingRecords } from '../ops/lib/table.ts';
import { firstDifference } from '../ops/lib/trace.ts';
import { compareRows, expectedChains, expectedRows, readEnum } from '../ops/rows.ts';
import { readCounts, readRowName } from '../ops/twin.ts';
import { readPins } from '../../pins/pins.ts';

const TABLE = join(import.meta.dirname, '../ops/rows/src/table.rt');

test('an enum of the official source is read with the fields of its variants', () => {
  const source = 'pub enum Other {\n    A,\n}\n\n#[derive(Pack)]\npub enum Op<\'a> {\n    /// One.\n    Neg,\n    ToWhole(Mode, Rounding),\n    // Two.\n    Call(SystemCall<\'a>),\n}\n';
  assert.deepEqual(readEnum(source, 'Op'), [
    { name: 'Neg', fields: [] },
    { name: 'ToWhole', fields: ['Mode', 'Rounding'] },
    { name: 'Call', fields: ["SystemCall<'a>"] },
  ]);
  assert.throws(() => readEnum(source, 'Missing'), /there is no enum Missing/);
});

test('the official source asks for rows of each kind', () => {
  const rows = expectedRows();
  for (const name of [
    'Add(Strict) u8,u8 u8', 'Add(AnyNan) maybe_f32,f32 f32', 'Add(Strict) maybe_f32,f32 maybe_f32', 'Shl(Wrapping) i128,u8 i128', 'Neg u8 u8',
    'ToWhole(AnyNan,TiesEven) maybe_f64 f64', 'MulAdd(Strict) f32,f32,f32 f32', 'BitCast f64 usize', 'ChooseBits maybe_f32 f32',
    'WideningMul i32,i32,i32,i32 u32,i32', 'OverflowingAdd usize,u64,bool usize,bool', 'FunnelShr u16,u16,i128 u16', 'Select bool,raw,nonnull raw', 'ThreeWay raw,raw i8',
  ]) assert.ok(rows.has(name), name);
  for (const name of ['Add(AnyNan) u8,u8 u8', 'Add(Wrapping) f32,f32 f32', 'Abs(Strict) u8 u8', 'Shl(Saturating) u8,u8 u8', 'Minimum(Strict) u8,u8 u8', 'RoundingCast(AnyNan) f32 maybe_f32']) {
    assert.ok(!rows.has(name), name);
  }
});

test('there are rows of operators that must stay several', () => {
  const chains = expectedChains();
  assert.equal(chains.size, 146);
  for (const name of [
    'MulThenAdd(AnyNan) f32,f32,f32 f32', 'SubOfMul(Strict) maybe_f64,maybe_f64,maybe_f64 maybe_f64', 'ErrorOfMul(AnyNan) f64,f64 f64',
    'Canonical(ToWhole(Strict,TiesEven)) maybe_f32 f32', 'IsNan(MulAdd(AnyNan)) f32,f32,f32 bool', 'DivisionHolds i128,i128 bool',
  ]) assert.ok(chains.has(name), name);
});

test('a row that is missing, one that nobody asked for and one that is there twice are told', () => {
  const wanted = new Set(['Neg u8 u8', 'Not u8 u8']);
  assert.deepEqual(compareRows(['Neg u8 u8', 'Not u8 u8'], wanted), []);
  assert.deepEqual(compareRows(['Neg u8 u8', 'Abs(Strict) i8 i8'], wanted), ['the table has no row Not u8 u8', 'nothing asks for the row Abs(Strict) i8 i8']);
  assert.deepEqual(compareRows(['Neg u8 u8', 'Neg u8 u8', 'Not u8 u8'], wanted), ['two rows have the same name']);
});

test('the name of a row is read', () => {
  assert.deepEqual(readRowName('Canonical(ToWhole(AnyNan,TiesEven)) f32 f32'), { after: 'Canonical', op: 'ToWhole', mode: 'AnyNan', rounding: 'TiesEven', operands: ['f32'], results: ['f32'] });
  assert.deepEqual(readRowName('Canonical maybe_f32 f32'), { after: undefined, op: 'Canonical', mode: undefined, rounding: undefined, operands: ['maybe_f32'], results: ['f32'] });
  assert.deepEqual(readRowName('OverflowingAdd u8,u8,bool u8,bool').results, ['u8', 'bool']);
  assert.throws(() => readRowName('Add u8,u8'), /is no name of a row/);
});

test('the interpreter gives all parts but those that go through very many cases', () => {
  assert.deepEqual(PARTS.filter((part) => !INTERPRETED.includes(part)), ['Cross', 'Sweep', 'All']);
});

test('the number of a record tells which cases it is about', () => {
  assert.deepEqual(placeOf((1234n << 32n) | (6n << 16n) | 255n), { row: 1234, part: 'All', chunk: 255 });
  assert.throws(() => placeOf(7n << 16n), /there is no part/);
  assert.throws(() => readRecords(Buffer.alloc(24)), /cut off/);
});

test('every tier has the edges, and more cases than the one before', () => {
  const { quick, change, adoption } = TIER_PARTS;
  assert.deepEqual(quick, ['Edges']);
  assert.deepEqual(change, ['Edges', 'Whole', 'First', 'Sweep']);
  assert.deepEqual(adoption, PARTS);
});

test('answers for another table or of another compiler are refused', () => {
  const folder = mkdtempSync(join(tmpdir(), 'vega-ops-'));
  try {
    const file = join(folder, 'answers.bin');
    writeFileSync(file, Buffer.concat([Buffer.from(new BigUint64Array([0x12n]).buffer), Buffer.from('0123456789abcdef', 'hex'), Buffer.from(new BigUint64Array([5n, 6n]).buffer)]));
    assert.deepEqual(readAnswers('0000000000000012', '0123456789abcdef55', file), new Map([[5n, 6n]]));
    assert.throws(() => readAnswers('0000000000000013', '0123456789abcdef55', file), /has the answers for the table 0000000000000012/);
    assert.throws(() => readAnswers('0000000000000012', '1123456789abcdef55', file), /has the answers of the compiler 0123456789abcdef/);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test('there are answers of the pinned compiler for every row, and for all f32 in whole chunks', () => {
  const bytes = readFileSync(ANSWERS);
  assert.equal(bytes.toString('hex', 8, 16), readPins().compiler.sha256.slice(0, 16));
  const places = [...readRecords(bytes.subarray(16)).keys()].map(placeOf);
  const rows = expectedRows().size + expectedChains().size;
  for (const part of ['Edges', 'First', 'Rest'] as const) assert.equal(places.filter((place) => place.part === part).length, rows, part);
  const all = Map.groupBy(places.filter(({ part }) => part === 'All'), ({ row }) => row);
  assert.ok(all.size >= 35);
  for (const chunks of all.values()) assert.equal(chunks.length, 256);
});

const NAMES = ['Neg u8 u8', 'Not u8 u8'];
const RIGHT = new Map([[0n, 7n], [1n << 32n, 8n]]);
const run = (stack: string, ended: string, words: readonly bigint[]): { name: string; stack: string; ended: string; output: Buffer } => ({ name: 'table', stack, ended, output: Buffer.from(new BigUint64Array(words).buffer) });
const WHOLE = [0n, 7n, 1n << 32n, 8n];

test('a program that prints all records twice is right', () => {
  assert.deepEqual(examineRuns(NAMES, RIGHT, [run('00', '0', WHOLE), run('a5', '0', WHOLE)], 'O1'), { mismatches: [], problems: [] });
});

test('a program that prints another hash is wrong, whatever is in its stack', () => {
  const { mismatches, problems } = examineRuns(NAMES, RIGHT, [run('00', '0', WHOLE), run('a5', '0', [0n, 7n, 1n << 32n, 9n])], 'O3');
  assert.deepEqual(mismatches, [{ row: 1, part: 'Edges', chunk: 0, source: 'O3' }]);
  assert.deepEqual(problems, []);
});

test('a program that prints less, ends otherwise or does not run at all is a problem', () => {
  const problemsOf = (...runs: ReturnType<typeof run>[]): readonly string[] => examineRuns(NAMES, RIGHT, runs, 'O1').problems;
  assert.match(problemsOf(run('00', '0', []), run('a5', '0', WHOLE)).join(), /with 00 in its stack, a program ended with 0, and the first record that it lacks is of Neg u8 u8/);
  assert.match(problemsOf(run('00', '0', WHOLE), run('a5', '0', WHOLE.slice(0, 2))).join(), /with a5 .* lacks is of Not u8 u8 \(row 1, Edges 0\)/);
  assert.match(problemsOf(run('00', '132', WHOLE), run('a5', '0', WHOLE)).join(), /ended with 132, after all records/);
  assert.match(problemsOf(run('00', '0', WHOLE)).join(), /with a5 in its stack, a program ended with nothing/);
});

test('the records of others are compared, and those that are missing here are told', () => {
  const others = new Map([[0n, 7n], [1n << 32n, 9n], [2n << 32n, 1n], [1n << 16n, 1n]]);
  assert.deepEqual(compareRecords('x86-64', RIGHT, others), { mismatches: [{ row: 1, part: 'Edges', chunk: 0, source: 'x86-64' }], count: 2 });
  assert.deepEqual(missingRecords(others, { numbers: [0, 1], parts: ['Edges'] }, [0n]), [1n << 32n]);
  assert.deepEqual(missingRecords(others, { numbers: [0, 1, 2], parts: PARTS }, [...RIGHT.keys()]), [2n << 32n, 1n << 16n]);
});

test('the first pair that differs is found, also if one side has more', () => {
  assert.equal(firstDifference([[1n, 2n], [3n, 4n]], [[1n, 2n], [3n, 4n]]), undefined);
  assert.equal(firstDifference([[1n, 2n], [3n, 5n]], [[1n, 2n], [3n, 4n]]), 1);
  assert.equal(firstDifference([[1n, 2n]], [[1n, 2n], [3n, 4n]]), 1);
  assert.equal(firstDifference([[1n, 2n], [3n, 4n]], [[1n, 2n]]), 1);
});

test('instructions that multiply and add at once are counted, and no others', () => {
  const lines = ['fmadd\ts0, s1, s2, s3', 'fmsub\td0, d1, d2, d3', 'fnmadd\ts0, s1, s2, s3', 'fnmsub\ts0, s1, s2, s3', 'fmla.4s\tv0, v1, v2', 'fmls\tv0.2d, v1.2d, v2.2d', 'fmla\ts0, s1, v2.s[0]'];
  assert.equal(countInstructions(lines.map((line) => `     4c4:      \t${line}\n`).join('')), lines.length);
  assert.equal(countInstructions(['madd\tx0, x1, x2, x3', 'fmul\ts0, s1, s2', 'fadd\ts0, s1, s2', 'mla.4s\tv0, v1, v2', 'fmaxnm\ts0, s1, s2'].map((line) => `     4c4:      \t${line}\n`).join('')), 0);
});

test('each row is in one group', () => {
  const numbers = Array.from({ length: 3243 }, (_, index) => index);
  const groups = groupsOf(numbers, 100);
  assert.equal(groups.length, 33);
  assert.deepEqual(groups.flat().toSorted((a, b) => a - b), numbers);
  assert.ok(groups.every((group) => group.length <= 100));
});

test('the counts of the twin are read', () => {
  assert.deepEqual(readCounts('{"cases":3,"defined":2,"nans":1}\n'), { cases: 3, defined: 2, nans: 1 });
  assert.throws(() => readCounts('{"cases":3}'), /lacks a count/);
});

test('the table has a list for each enum, and copies of it lack one variant', () => {
  const source = readFileSync(TABLE, 'utf8');
  const copies = withoutVariants(source);
  assert.deepEqual(copies.map(({ variant }) => variant.split('::')[0]), ['Mode', 'Rounding', 'IntTy', 'Format', 'Ty', 'UnaryOp', 'BinaryOp', 'WideOp']);
  for (const copy of copies) assert.equal(copy.source.split('\n').length, source.split('\n').length - 1);
});
