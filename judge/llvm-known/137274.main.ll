target triple = "arm64-apple-macosx14.4.0"

declare i64 @test(ptr)
declare i32 @printf(ptr, ...)
@line = private constant [11 x i8] c"%llu %lld\0A\00"
@buf = global [4 x i32] [i32 1, i32 2, i32 7, i32 3], align 8

; Prints the quotient result / address and the difference from the right product.
define i32 @main() {
  %cell = alloca i64, align 8
  %base = ptrtoint ptr @buf to i64
  store i64 %base, ptr %cell, align 8
  %r = call i64 @test(ptr %cell)
  %a = add i64 %base, 8
  %q = udiv i64 %r, %a
  %e = mul i64 %a, 7
  %d = sub i64 %r, %e
  %p = call i32 (ptr, ...) @printf(ptr @line, i64 %q, i64 %d)
  ret i32 0
}
