target triple = "arm64-apple-macosx14.4.0"

declare void @test(i128, i128)
declare i32 @printf(ptr, ...)
@fmt = private constant [46 x i8] c"%llu %llu %llu %llu %llu %llu %llu %llu %llu\0A\00"

define void @func(i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i128 %x, i128 %y) {
  %xl = trunc i128 %x to i64
  %xs = lshr i128 %x, 64
  %xh = trunc i128 %xs to i64
  %yl = trunc i128 %y to i64
  %ys = lshr i128 %y, 64
  %yh = trunc i128 %ys to i64
  call i32 (ptr, ...) @printf(ptr @fmt, i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i64 %xl, i64 %xh, i64 %yl, i64 %yh)
  ret void
}

define i32 @main() {
  ; arg1 = 2 * 2^64 + 1, arg2 = 4 * 2^64 + 3
  call void @test(i128 36893488147419103233, i128 73786976294838206467)
  call void @test(i128 -1, i128 5)
  ret i32 0
}
