/* Tests of what `judge/ir-spelling` finds in the text of a module. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { oddNumbers } from '../ir-spelling/spelling.ts';

test('each number that not every LLVM reads is found with its line', () => {
  const module = ['define float @f() {', '  %a = fadd float 0.1, 1.0', '  %b = fmul double %a, -2.5e-3', '  %c = fadd float %b, f0x3DCCCCCD', '  %d = fadd float %c, +inf', '  %e = fadd <2 x float> <float 3., float -nan>, %v', '}'].join('\n');
  assert.deepEqual(oddNumbers(module), ['line 2: 0.1', 'line 2: 1.0', 'line 3: -2.5e-3', 'line 4: f0x3DCCCCCD', 'line 5: +inf', 'line 6: 3.', 'line 6: -nan']);
});

test('names, attributes, comments and the numbers that all read are left alone', () => {
  const module = [
    'target triple = "arm64-apple-macosx14.4.0"',
    '@"7.46c28363a988db44.4097024::entry" = external global [4 x i8]',
    '  %x.1 = fadd float 0x3FB99999A0000000, -0x1p3 ; was 0.1',
    '  %t = add i64 -1, 12',
    '  br label %bb1.2',
    '  call void @llvm.memset.p0.i64(ptr %x.1, i8 0, i64 8, i1 false)',
    '  %info = call i32 @f.12.3(i32 7)',
    '!7 = !DIFile(filename: "a/1.5.rs", directory: ".")',
  ].join('\n');
  assert.deepEqual(oddNumbers(module), []);
});
