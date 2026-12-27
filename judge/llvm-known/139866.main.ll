target triple = "arm64-apple-macosx14.4.0"

declare i64 @fshl0(i64, i64)
declare void @shl_core(ptr, ptr, ptr, ptr)
declare i32 @printf(ptr, ...)
@one = private constant [6 x i8] c"%llu\0A\00"
@two = private constant [11 x i8] c"%llu %llu\0A\00"

@out = global i128 0, align 16
@half = global i16 0, align 8
@dst = global [8 x i8] zeroinitializer
@src = global [8 x i8] c"abcdefgh"

define i32 @main() {
  %a = call i64 @fshl0(i64 0, i64 1)
  %p = call i32 (ptr, ...) @printf(ptr @one, i64 %a)
  %b = call i64 @fshl0(i64 1234605616436508552, i64 -1)
  %q = call i32 (ptr, ...) @printf(ptr @one, i64 %b)
  call void @shl_core(ptr @out, ptr @half, ptr @dst, ptr @src)
  %v = load i128, ptr @out, align 16
  %lo = trunc i128 %v to i64
  %s = lshr i128 %v, 64
  %hi = trunc i128 %s to i64
  %r = call i32 (ptr, ...) @printf(ptr @two, i64 %hi, i64 %lo)
  ret i32 0
}
