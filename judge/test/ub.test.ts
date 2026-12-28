/* Tests of `judge/ub`: what stands in for an instruction does the same, and what a program must not do is reported. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { IS_KEEPING, KEPT } from '../../chain/lib/kept.ts';
import { run } from '../../chain/lib/run.ts';
import { appleTools } from '../../pins/apple.ts';
import { compileOwn, interpret, type Interpreted, modulesOf, readInterpreted } from '../ub/run.ts';
import { enterProgram, withStandins } from '../ub/standins.ts';

const FOLDER = mkdtempSync(join(tmpdir(), 'vega-ub-'));
after(() => rmSync(FOLDER, { recursive: true }));
const OWN = compileOwn(FOLDER);

const START = `@line = private constant [4 x i8] c"%d\\0A\\00"
@local = hidden thread_local global [8 x i8] zeroinitializer, align 8
declare i32 @printf(ptr, ...)
declare void @llvm.assume(i1)
declare ptr @llvm.threadlocal.address.p0(ptr)
declare void @llvm.lifetime.start.p0(ptr)
declare void @llvm.lifetime.end.p0(ptr)
declare i8 @rattle_spawn(ptr, ptr, i64)
`;

let count = 0;

/** Interprets a program that is written as `translate` writes one: some functions, and the lines of its `main`. */
function judge(lines: string, expected: string, functions = ''): Interpreted {
  const name = `p${(count += 1)}`;
  const module = join(FOLDER, `${name}.000.ll`);
  writeFileSync(module, `${START}${functions}\ndefine i8 @"${name}.rattle_main"() {\n${lines}\n  ret i8 0\n}\n`);
  return interpret(name, [module], OWN, FOLDER, Buffer.from(expected));
}

/** Gives the lines that compute an `i32` and print it. */
function printed(lines: readonly string[], value: string): string {
  return [...lines, `call i32 (ptr, ...) @printf(ptr @line, i32 ${value})`].map((line) => `  ${line}`).join('\n');
}

/** An atomic update of the number 12, what it leaves there, and what it gives. */
const UPDATES: readonly (readonly [string, number, number])[] = [
  ['xchg', 10, 10],
  ['add', 10, 22],
  ['sub', 10, 2],
  ['and', 10, 8],
  ['or', 10, 14],
  ['xor', 10, 6],
  ['nand', 10, -9],
  ['max', 10, 12],
  ['max', -1, 12],
  ['max', 13, 13],
  ['min', 10, 10],
  ['min', -1, -1],
  ['umax', 10, 12],
  ['umax', -1, -1],
  ['umin', 10, 10],
  ['umin', -1, 12],
];

test('an atomic update gives what was there and leaves the new value', () => {
  for (const [operator, value, left] of UPDATES) {
    const start = ['%place = alloca i32, align 4', 'store i32 12, ptr %place, align 4', `%old = atomicrmw ${operator} ptr %place, i32 ${value} acq_rel`, 'fence seq_cst', '%left = load i32, ptr %place, align 4'];
    assert.deepEqual(judge(`${printed(start, '%old')}\n${printed([], '%left')}`, `12\n${left}\n0\n`), { kind: 'pass', what: '' }, `${operator} ${value}`);
  }
});

test('a compare and exchange writes only if it finds what it expects', () => {
  for (const [expected, left, same] of [[12, 7, 1], [13, 12, 0]] as const) {
    const start = [
      '%place = alloca i32, align 4',
      'store i32 12, ptr %place, align 4',
      `%pair = cmpxchg ptr %place, i32 ${expected}, i32 7 acq_rel acquire`,
      '%old = extractvalue { i32, i1 } %pair, 0',
      '%bit = extractvalue { i32, i1 } %pair, 1',
      '%same = zext i1 %bit to i32',
      '%left = load i32, ptr %place, align 4',
    ];
    assert.deepEqual(judge([printed(start, '%old'), printed([], '%same'), printed([], '%left')].join('\n'), `12\n${same}\n${left}\n0\n`), { kind: 'pass', what: '' });
  }
});

/** Calls of functions that `llubi` doesn't know: the type, the call, and the bits of its result. */
const CALLS: readonly (readonly [string, string, number])[] = [
  ['float', '@llvm.floor.f32(float -1.5)', 0xc0000000],
  ['float', '@llvm.ceil.f32(float -1.5)', 0xbf800000],
  ['float', '@llvm.trunc.f32(float -1.5)', 0xbf800000],
  ['float', '@llvm.round.f32(float 2.5)', 0x40400000],
  ['float', '@llvm.roundeven.f32(float 2.5)', 0x40000000],
  ['float', '@llvm.sqrt.f32(float 2.0)', 0x3fb504f3],
  ['float', '@llvm.arithmetic.fence.f32(float 2.0)', 0x40000000],
  ['i32', '@llvm.smul.fix.sat.i32(i32 65536, i32 -65536, i32 0)', -0x80000000],
  ['i32', '@llvm.smul.fix.sat.i32(i32 -65536, i32 -65536, i32 0)', 0x7fffffff],
  ['i32', '@llvm.umul.fix.sat.i32(i32 65536, i32 65536, i32 0)', -1],
  ['i32', '@llvm.umul.fix.sat.i32(i32 6, i32 7, i32 0)', 42],
];

test('a function that the interpreter does not know is another that it can read', () => {
  for (const [type, call, bits] of CALLS) {
    const declared = `declare ${type} ${call.replaceAll(/(float|i32) [-\d.]+/g, '$1')}`;
    assert.deepEqual(judge(printed([`%own = call ${type} ${call}`, `%bits = bitcast ${type} %own to i32`], '%bits'), `${bits | 0}\n0\n`, declared), { kind: 'pass', what: '' }, call);
  }
  const bytes = (values: readonly number[]): string => `<16 x i8> <${values.map((value) => `i8 ${value}`).join(', ')}>`;
  const [table, places] = [Array.from({ length: 16 }, (_, index) => index + 65), [3, 15, 16, -1, ...Array<number>(12).fill(0)]].map(bytes);
  const lines = [`%own = call <16 x i8> @llvm.aarch64.neon.tbl1.v16i8(${table}, ${places})`, '%four = bitcast <16 x i8> %own to <4 x i32>', '%bits = extractelement <4 x i32> %four, i64 0'];
  assert.deepEqual(judge(printed(lines, '%bits'), `${68 + 80 * 256}\n0\n`, 'declare <16 x i8> @llvm.aarch64.neon.tbl1.v16i8(<16 x i8>, <16 x i8>)'), { kind: 'pass', what: '' });
});

test('what stands in for them agrees with the machine', () => {
  const [source, program] = [join(FOLDER, 'compare.c'), join(FOLDER, 'compare')];
  writeFileSync(
    source,
    `#include "${join(import.meta.dirname, '../ub/standins.c')}"
#include <math.h>
#include <stdio.h>
#define SAME(own, wanted) do { __typeof__(wanted) got = own, right = wanted; if (memcmp(&got, &right, sizeof got) && !(got != got && right != right)) { printf("%s is wrong for %a\\n", #own, (double)x); return 1; } } while (0)
#define ALL(suffix, f) SAME(standin_floor_##suffix(x), floor##f(x)); SAME(standin_ceil_##suffix(x), ceil##f(x)); SAME(standin_trunc_##suffix(x), trunc##f(x)); \\
    SAME(standin_round_##suffix(x), round##f(x)); SAME(standin_roundeven_##suffix(x), rint##f(x)); SAME(standin_sqrt_##suffix(x), sqrt##f(x))
static uint64_t state = 1;
static uint64_t next(void) { state ^= state << 13; state ^= state >> 7; return state ^= state << 17; }
static int f64(double x) { ALL(f64, ); return 0; }
static int f32(float x) { ALL(f32, f); return 0; }
int main(void) {
    for (int i = 0; i < 3000000; i++) {
        uint64_t r = next();
        // Any bits, a number whose fraction matters, and one that is exactly between two others.
        uint64_t b = i % 3 == 0 ? r : (r & 0x800fffffffffffff) | (1015 + next() % 70) << 52;
        uint32_t c = i % 3 == 0 ? (uint32_t)r : ((uint32_t)r & 0x807fffff) | (uint32_t)(120 + next() % 35) << 23;
        double half = (double)((int64_t)(r % 4001) - 2000) / 2;
        if (i % 3 == 2 ? f64(half) || f32((float)half) : f64(from_f64(b)) || f32(from_f32(c))) return 1;
    }
    for (int a = -128; a < 256; a++) for (int b = -128; b < 256; b++) {
        int x = a * 1000 + b, all = a * b;
        if (a < 128 && b < 128) SAME((int)standin_smul_fix_sat_i8((int8_t)a, (int8_t)b, 0), all > 127 ? 127 : all < -128 ? -128 : all);
        if (a >= 0 && b >= 0) SAME((int)standin_umul_fix_sat_i8((uint8_t)a, (uint8_t)b, 0), all > 255 ? 255 : all);
    }
    return 0;
}
`,
  );
  const { clang, sdk } = appleTools();
  run(clang, ['-isysroot', sdk, '-O2', '-fno-builtin', '-ffp-contract=off', source, '-o', program]);
  const { status, stdout } = spawnSync(program, { encoding: 'utf8' });
  assert.deepEqual([status, stdout], [0, '']);
});

test('a pointer that was a number and then in memory is still one', () => {
  const lines = ['%room = alloca [8 x i8], align 8', '%place = alloca [16 x i8], align 8', '%inside = getelementptr i8, ptr %place, i64 8', 'store i32 5, ptr %inside, align 8'];
  const back = ['%own = ptrtoint ptr %place to i64', '%next = add i64 %own, 8', '%pointer = inttoptr i64 %next to ptr', 'store ptr %pointer, ptr %room, align 1', '%again = load ptr, ptr %room, align 1', '%value = load i32, ptr %again, align 8'];
  assert.deepEqual(judge(printed([...lines, ...back], '%value'), '5\n0\n'), { kind: 'pass', what: '' });
});

test('a thread has its own thread-locals', () => {
  const show = (at: string): string => [`  %${at} = call ptr @llvm.threadlocal.address.p0(ptr @local)`, `  %${at}.value = load i32, ptr %${at}, align 8`, `  call i32 (ptr, ...) @printf(ptr @line, i32 %${at}.value)`].join('\n');
  const entry = `define void @entry(ptr %argument) {\n${show('here')}\n  store i32 9, ptr %here, align 8\n${show('after')}\n  ret void\n}`;
  assert.deepEqual(judge(`${show('here')}\n  store i32 7, ptr %here, align 8\n  call i8 @rattle_spawn(ptr @entry, ptr null, i64 0)\n${show('after')}`, '0\n0\n9\n7\n0\n', entry), { kind: 'pass', what: '' });
  assert.throws(() => enterProgram('p', ['@local = hidden thread_local global [8 x i8] c"12345678", align 8\n']), /doesn't know a thread-local like/);
});

/** What a program must not do: the lines of `main`, what `llubi` says of them, and a function that they use. */
const REPORTED: Readonly<Record<string, readonly [string, RegExp, string?]>> = {
  'an address that is not aligned': ['  %p = alloca [16 x i8], align 8\n  %q = getelementptr i8, ptr %p, i64 1\n  store i32 1, ptr %q, align 4', /Misaligned memory access/],
  'a load of what nothing has set': ['  %p = alloca i32\n  %v = load i32, ptr %p, align 4, !noundef !{}', /contains undefined bits/],
  'a load outside its range': ['  %p = alloca i8\n  store i8 7, ptr %p\n  %v = load i8, ptr %p, !range !{i8 0, i8 2}, !noundef !{}', /violates !noundef/],
  'a load of null': ['  %p = alloca ptr\n  store ptr null, ptr %p\n  %v = load ptr, ptr %p, !nonnull !{}, !noundef !{}', /violates !noundef/],
  'an argument outside its range': ['  call void @own(i8 7)', /violates noundef/, 'define void @own(i8 noundef range(i8 0, 2) %it) {\n  ret void\n}'],
  'an argument that is null': ['  call void @own(ptr null)', /violates noundef/, 'define void @own(ptr noundef nonnull %it) {\n  ret void\n}'],
  'an argument that is not aligned': ['  %p = alloca [16 x i8], align 8\n  %q = getelementptr i8, ptr %p, i64 1\n  call void @own(ptr %q)', /violates noundef/, 'define void @own(ptr noundef align 8 %it) {\n  ret void\n}'],
  'a call through a pointer with other types': ['  %p = alloca ptr\n  store ptr @own, ptr %p\n  %q = load ptr, ptr %p\n  call void %q(i1 true)', /mismatched signature/, 'define void @own(i8 %it) {\n  ret void\n}'],
  'a variable after its life': ['  %p = alloca i32\n  call void @llvm.lifetime.start.p0(ptr %p)\n  store i32 1, ptr %p\n  call void @llvm.lifetime.end.p0(ptr %p)\n  store i32 2, ptr %p', /dead memory object/],
  'a place outside a variable': ['  %p = alloca i32\n  %q = getelementptr i8, ptr %p, i64 4\n  store i32 1, ptr %q, align 4', /out of bounds/],
  'a result that is too large, and is only printed': ['  %p = alloca i32\n  store i32 2147483647, ptr %p\n  %v = load i32, ptr %p\n  %w = add nsw i32 %v, 1\n  call i32 (ptr, ...) @printf(ptr @line, i32 %w)', /[Pp]oison/],
  'a constant that is written': ['  store i8 1, ptr @line', /write to a constant/],
  'an assumption that is false': ['  call void @llvm.assume(i1 false)', /Assume on false/],
  'an end that is reached': ['  br i1 true, label %end, label %other\nend:\n  unreachable\nother:', /Unreachable code/],
  'a number of bits to shift by that is too large': ['  %p = alloca i32\n  store i32 40, ptr %p\n  %by = load i32, ptr %p\n  %v = shl i32 1, %by\n  %bit = icmp eq i32 %v, 0\n  br i1 %bit, label %one, label %other\none:\n  br label %other\nother:', /Branch on poison/],
};

test('what a program must not do is reported', () => {
  for (const [name, [lines, what, functions]] of Object.entries(REPORTED)) {
    const found = judge(lines, '0\n', functions);
    assert.equal(found.kind, 'undefined', `${name}: ${found.what}`);
    assert.match(found.what, what, name);
  }
});

test('the README names the promises that are not looked at', () => {
  const pass = { kind: 'pass', what: '' };
  const call = '  %p = alloca i32\n  call void @own(ptr %p, ptr %p)';
  assert.deepEqual(judge(call, '0\n', 'define void @own(ptr noalias %a, ptr %b) {\n  store i32 1, ptr %a\n  store i32 2, ptr %b\n  %v = load i32, ptr %a\n  ret void\n}'), pass);
  assert.deepEqual(judge(call, '0\n', 'define void @own(ptr readonly %a, ptr %b) {\n  store i32 1, ptr %a\n  ret void\n}'), pass);
  assert.deepEqual(judge(`${call}\n  %q = load ptr, ptr @kept\n  store i32 1, ptr %q`, '0\n', '@kept = global ptr null\ndefine void @own(ptr captures(none) %a, ptr %b) {\n  store ptr %a, ptr @kept\n  ret void\n}'), pass);
  assert.deepEqual(judge('  %p = alloca i32\n  store i32 1, ptr %p\n  %v = load i32, ptr %p, !invariant.load !{}\n  store i32 2, ptr %p\n  %w = load i32, ptr %p, !invariant.load !{}', '0\n'), pass);
  assert.deepEqual(judge('  call void @own()', '0\n', 'define void @own() noreturn {\n  ret void\n}'), pass);
});

test('a program without an end, one that cannot be read, and one with another output are told apart', () => {
  const pass = { kind: 'pass', what: '' };
  assert.deepEqual(judge('  call void @own(i32 0)', '133\n', 'define void @own(i32 %depth) {\n  %more = add i32 %depth, 1\n  call void @own(i32 %more)\n  ret void\n}'), pass);
  assert.match(judge('  call void @own(i32 0)', '0\n', 'define void @own(i32 %depth) {\n  %more = add i32 %depth, 1\n  call void @own(i32 %more)\n  ret void\n}').what, /ended with 133/);
  assert.match(judge(printed([], '1'), '2\n0\n').what, /^it wrote 2 bytes and ended with 0, which isn't what/);
  assert.match(judge('  %v = call i32 @llvm.unknown()', '0\n', 'declare i32 @llvm.unknown()').what, /^it could not be interpreted: /);
  assert.match(judge('  this is no IR', '0\n').what, /^its modules could not be linked: /);
  const [stdout, stderr] = [Buffer.from('a'), ''];
  assert.deepEqual(readInterpreted({ status: 3, stdout, stderr }, Buffer.from('a3\n')), pass);
  assert.equal(readInterpreted({ status: null, stdout, stderr }, Buffer.from('a3\n')).kind, 'other');
});

test('a program that has passed is not interpreted again, unless something of it is another', () => {
  /** Interprets a program that prints a number, and gives what came out, and whether it was interpreted. */
  const interpreted = (value: string, expected: string, own = OWN): string => {
    const work = mkdtempSync(join(FOLDER, 'kept-'));
    const module = join(work, 'same.000.ll');
    writeFileSync(module, `${START}\ndefine i8 @"same.rattle_main"() {\n${printed([], value)}\n  ret i8 0\n}\n`);
    const { kind } = interpret('same', [module], own, work, Buffer.from(expected));
    return `${kind} ${readFileSync(join(work, 'same.pass'), 'utf8') === MARK ? 'taken' : 'interpreted'}`;
  };
  const MARK = 'this was kept';
  const other = join(FOLDER, 'other.ll');
  writeFileSync(other, 'declare void @nothing()\n');
  const kept = join(FOLDER, 'kept');
  [process.env[KEPT], process.env[IS_KEEPING]] = [kept, 'yes'];
  try {
    assert.equal(interpreted('5', '5\n0\n'), 'pass interpreted');
    assert.equal(interpreted('6', '5\n0\n'), 'other interpreted');
    delete process.env[IS_KEEPING];
    const files = readdirSync(kept, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile());
    assert.equal(files.length, 1);
    for (const { parentPath, name } of files) writeFileSync(join(parentPath, name), MARK);
    assert.equal(interpreted('5', '5\n0\n'), 'pass taken');
    assert.equal(interpreted('6', '5\n0\n'), 'other interpreted');
    assert.equal(interpreted('5', '6\n0\n'), 'other interpreted');
    assert.equal(interpreted('5', '5\n0\n', [...OWN, other]), 'pass interpreted');
  } finally {
    delete process.env[KEPT];
    delete process.env[IS_KEEPING];
  }
});

test('a program that the translator wrote nothing for is not lost', () => {
  assert.deepEqual([...modulesOf(['1', '12'], ['1.001.ll', '1.000.ll', '13.000.ll'])], [['1', ['1.000.ll', '1.001.ll']], ['12', []]]);
});

test('an operator that nobody has written down is refused', () => {
  assert.throws(() => withStandins('  %a = atomicrmw uinc_wrap ptr %p, i32 1 acq_rel'), /doesn't know what atomicrmw uinc_wrap does/);
});
