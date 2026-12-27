target triple = "arm64-apple-macosx14.4.0"

declare i128 @foo(i128, i128)
declare i32 @printf(ptr, ...)
@line = private constant [11 x i8] c"%llu %llu\0A\00"

define internal void @show(i128 %v) {
  %lo = trunc i128 %v to i64
  %s = lshr i128 %v, 64
  %hi = trunc i128 %s to i64
  %p = call i32 (ptr, ...) @printf(ptr @line, i64 %hi, i64 %lo)
  ret void
}

define i32 @main() {
  %r0 = call i128 @foo(i128 0, i128 1)
  call void @show(i128 %r0)
  %r1 = call i128 @foo(i128 5, i128 3)
  call void @show(i128 %r1)
  %r2 = call i128 @foo(i128 18446744073709551616, i128 1)
  call void @show(i128 %r2)
  %r3 = call i128 @foo(i128 7, i128 7)
  call void @show(i128 %r3)
  ret i32 0
}
