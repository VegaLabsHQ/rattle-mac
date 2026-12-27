target triple = "arm64-apple-macosx14.4.0"

declare i1 @any_overflow_v3i64(ptr, ptr)
declare i1 @any_overflow_v6i32(ptr, ptr)
declare i1 @any_overflow_v4i64(ptr, ptr)
declare i1 @any_overflow_v8i32(ptr, ptr)
declare i1 @any_overflow_v16i16(ptr, ptr)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"
@a0 = global [3 x i64] [i64 -3, i64 1, i64 1], align 32
@b0 = global [3 x i64] [i64 5, i64 1, i64 1], align 32
@a1 = global [3 x i64] [i64 1, i64 1, i64 -9223372036854775808], align 32
@b1 = global [3 x i64] [i64 1, i64 1, i64 -1], align 32
@a2 = global [6 x i32] [i32 -3, i32 1, i32 1, i32 -7, i32 2, i32 0], align 32
@b2 = global [6 x i32] [i32 5, i32 1, i32 1, i32 9, i32 -4, i32 -8], align 32
@a3 = global [6 x i32] [i32 1, i32 1, i32 1, i32 1, i32 1, i32 -2147483648], align 32
@b3 = global [6 x i32] [i32 1, i32 1, i32 1, i32 1, i32 1, i32 -1], align 32
@a4 = global [4 x i64] [i64 -3, i64 1, i64 1, i64 -7], align 32
@b4 = global [4 x i64] [i64 5, i64 1, i64 1, i64 9], align 32
@a5 = global [4 x i64] [i64 1, i64 1, i64 1, i64 -9223372036854775808], align 32
@b5 = global [4 x i64] [i64 1, i64 1, i64 1, i64 -1], align 32
@a6 = global [8 x i32] [i32 -3, i32 1, i32 1, i32 -7, i32 2, i32 0, i32 5, i32 -1], align 32
@b6 = global [8 x i32] [i32 5, i32 1, i32 1, i32 9, i32 -4, i32 -8, i32 6, i32 -1], align 32
@a7 = global [8 x i32] [i32 1, i32 1, i32 1, i32 1, i32 1, i32 1, i32 1, i32 -2147483648], align 32
@b7 = global [8 x i32] [i32 1, i32 1, i32 1, i32 1, i32 1, i32 1, i32 1, i32 -1], align 32
@a8 = global [16 x i16] [i16 -3, i16 1, i16 1, i16 -7, i16 2, i16 0, i16 5, i16 -1, i16 -3, i16 1, i16 1, i16 -7, i16 2, i16 0, i16 5, i16 -1], align 32
@b8 = global [16 x i16] [i16 5, i16 1, i16 1, i16 9, i16 -4, i16 -8, i16 6, i16 -1, i16 5, i16 1, i16 1, i16 9, i16 -4, i16 -8, i16 6, i16 -1], align 32
@a9 = global [16 x i16] [i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 -32768], align 32
@b9 = global [16 x i16] [i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 1, i16 -1], align 32

define i32 @main() {
  %r0 = call i1 @any_overflow_v3i64(ptr @a0, ptr @b0)
  %z0 = zext i1 %r0 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z0)
  %r1 = call i1 @any_overflow_v3i64(ptr @a1, ptr @b1)
  %z1 = zext i1 %r1 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z1)
  %r2 = call i1 @any_overflow_v6i32(ptr @a2, ptr @b2)
  %z2 = zext i1 %r2 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z2)
  %r3 = call i1 @any_overflow_v6i32(ptr @a3, ptr @b3)
  %z3 = zext i1 %r3 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z3)
  %r4 = call i1 @any_overflow_v4i64(ptr @a4, ptr @b4)
  %z4 = zext i1 %r4 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z4)
  %r5 = call i1 @any_overflow_v4i64(ptr @a5, ptr @b5)
  %z5 = zext i1 %r5 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z5)
  %r6 = call i1 @any_overflow_v8i32(ptr @a6, ptr @b6)
  %z6 = zext i1 %r6 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z6)
  %r7 = call i1 @any_overflow_v8i32(ptr @a7, ptr @b7)
  %z7 = zext i1 %r7 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z7)
  %r8 = call i1 @any_overflow_v16i16(ptr @a8, ptr @b8)
  %z8 = zext i1 %r8 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z8)
  %r9 = call i1 @any_overflow_v16i16(ptr @a9, ptr @b9)
  %z9 = zext i1 %r9 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z9)
  ret i32 0
}
