/* Tests of how `judge/llvm-known` reads its list and compares it with what the compilers do. */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { checkReach, compareWrong, type Known, readIndex, withOwnNames } from '../llvm-known/run.ts';

const PROGRAM = { source: 'llvm/llvm-project#1', program: '1', answer: 'by hand', expected: '7\n' };

/** Reads a list with just these issues. */
function read(...issues: readonly object[]): ReturnType<typeof readIndex> {
  const folder = mkdtempSync(join(tmpdir(), 'vega-llvm-known-'));
  try {
    writeFileSync(join(folder, 'index.json'), JSON.stringify({ read: '2026-12-27', issues }));
    return readIndex(join(folder, 'index.json'));
  } finally {
    rmSync(folder, { recursive: true });
  }
}

test('a list has programs and issues that are left out for a reason', () => {
  const { programs, leftOut } = read(PROGRAM, { source: 'llvm/llvm-project#2', leftOut: 'It needs SVE.' });
  assert.equal(leftOut, 1);
  assert.deepEqual(programs, [{ source: 'llvm/llvm-project#1', program: '1', expected: '7\n', levels: ['O1', 'O2', 'O3'], options: [], wrong: { apple: [], llvm: [] }, how: { apple: 'printed', llvm: 'printed' }, reach: undefined }]);
});

test('an issue without a program, an answer or a known level is refused', () => {
  assert.throws(() => read({ source: 'a' }), /a has no program and doesn't say why/);
  assert.throws(() => read(PROGRAM, PROGRAM), /is there twice/);
  assert.throws(() => read({ ...PROGRAM, answer: undefined }), /doesn't say who knows the right output/);
  assert.throws(() => read({ ...PROGRAM, expected: '' }), /has no right output/);
  assert.throws(() => read({ ...PROGRAM, wrong: { llvm: ['O4'] } }), /has levels for llvm that are none/);
  assert.throws(() => read({ ...PROGRAM, wrong: { llvm: ['O0'] } }), /has levels for llvm that are none/);
});

test('what the clang of Apple gets wrong needs a reason, and only that', () => {
  assert.throws(() => read({ ...PROGRAM, wrong: { apple: ['O2'] } }), /doesn't say whether they can have this/);
  assert.throws(() => read({ ...PROGRAM, wrong: { llvm: ['O2'] }, reach: { defect: 3 } }), /is right with that clang/);
  assert.equal(read({ ...PROGRAM, levels: ['O0', 'O1'], wrong: { apple: ['O0'] } }).programs.length, 1);
  assert.deepEqual(read({ ...PROGRAM, wrong: { apple: ['O2'] }, reach: { defect: 3 } }).programs[0]?.reach, { defect: 3 });
});

test('a reason must name an open defect or a test that is there', () => {
  const folder = mkdtempSync(join(tmpdir(), 'vega-llvm-known-'));
  try {
    mkdirSync(join(folder, 'tests'));
    writeFileSync(join(folder, 'tests/cases.rs'), 'cases.add("lanes", "1", it.done());');
    const problems = (reach: Known['reach']): string[] => checkReach({ source: 'x', reach }, new Set([3]), folder);
    assert.deepEqual(problems({ unreachable: 'It needs a bfloat.' }), []);
    assert.deepEqual(problems({ defect: 3 }), []);
    assert.deepEqual(problems({ defect: 4 }), ['x is the defect 4, which is not open in the ledger']);
    assert.deepEqual(problems({ rule: 'tests/cases.rs::lanes' }), []);
    assert.deepEqual(problems({ rule: 'tests/cases.rs::other' }), ["x names the test tests/cases.rs::other, which isn't there"]);
    assert.deepEqual(problems({ rule: 'tests/lost.rs::lanes' }), ["x names the test tests/lost.rs::lanes, which isn't there"]);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test('a result that the list has otherwise is a problem, also a right one', () => {
  const known: Known = { source: 'x', program: '1', expected: '7\n', levels: ['O1', 'O2'], options: [], wrong: { apple: ['O2'], llvm: [] }, how: { apple: 'printed', llvm: 'printed' }, reach: { defect: 3 } };
  const printed = { how: 'printed', what: 'it printed "8"' } as const;
  assert.deepEqual(compareWrong(known, 'apple', new Map([['O2', printed]])), []);
  assert.deepEqual(compareWrong(known, 'apple', new Map()), ['x with apple at -O2 is right now, and index.json says that it is wrong']);
  assert.deepEqual(compareWrong(known, 'llvm', new Map([['O1', printed]])), ['x with llvm at -O1 is wrong, and index.json doesn\'t say so: it printed "8"']);
});

test('a compiler that failed and now gives a wrong program is news, and so is the reverse', () => {
  const issue = { ...PROGRAM, wrong: { apple: ['O2'] }, reach: { defect: 3 } };
  const [printed, failed] = [{ how: 'printed', what: 'it printed "8"' }, { how: 'no program', what: 'there is no program: SIGSEGV' }] as const;
  const problems = (how: object, found: typeof printed | typeof failed): string[] => read({ ...issue, ...how }).programs.flatMap((known) => compareWrong(known, 'apple', new Map([['O2', found]])));
  assert.deepEqual(problems({}, printed), []);
  assert.deepEqual(problems({ how: { apple: 'no program' } }, failed), []);
  assert.deepEqual(problems({ how: { apple: 'no program' } }, printed), ['llvm/llvm-project#1 with apple at -O2 is wrong in another way than index.json says, "no program": it printed "8"']);
  assert.deepEqual(problems({}, failed), ['llvm/llvm-project#1 with apple at -O2 is wrong in another way than index.json says, "printed": there is no program: SIGSEGV']);
  assert.throws(() => read({ ...issue, how: { apple: 'lost' } }), /doesn't say how it is wrong with apple/);
  assert.throws(() => read({ ...issue, how: { llvm: 'ended' } }), /doesn't say how it is wrong with llvm/);
});

test('only what a program defines gets another name', () => {
  const module = 'declare i32 @printf(ptr, ...)\n@line = private constant [3 x i8] c"%d\\00"\ndeclare i64 @f(i64)\n';
  const main = 'define i32 @main() {\n  %a = call i64 @f(i64 1)\n  %b = call i32 (ptr, ...) @printf(ptr @line, i64 %a)\n  ret i32 0\n}\n';
  const [first, second] = withOwnNames(['define preserve_mostcc i64 @f(i64 %x) {\n  ret i64 %x\n}\n', module + main], '5');
  assert.match(first ?? '', /^define preserve_mostcc i64 @f\.5\(i64 %x\)/);
  assert.match(second ?? '', /@printf\(ptr, \.\.\.\)\n@line\.5 = private[^]*declare i64 @f\.5\(i64\)[^]*define i32 @main\.5\(\)[^]*@f\.5\(i64 1\)[^]*@printf\(ptr @line\.5, i64 %a\)/);
});
