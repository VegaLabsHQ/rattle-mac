target triple = "arm64-apple-macosx14.4.0"

declare i32 @fshl_undef_shift_amount(i32, i32)
declare i32 @printf(ptr, ...)
@d = private constant [4 x i8] c"%u\0A\00"

define i32 @main() {
  ; fshl(0, 4, s) is 0, 1 or 2 for every s: print whether that holds
  %a = call i32 @fshl_undef_shift_amount(i32 0, i32 4)
  %af = freeze i32 %a
  %ac = icmp ult i32 %af, 3
  %az = zext i1 %ac to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %az)
  %b = call i32 @fshl_undef_shift_amount(i32 0, i32 0)
  %bf = freeze i32 %b
  call i32 (ptr, ...) @printf(ptr @d, i32 %bf)
  %c = call i32 @fshl_undef_shift_amount(i32 -1, i32 -1)
  %cf = freeze i32 %c
  call i32 (ptr, ...) @printf(ptr @d, i32 %cf)
  ret i32 0
}
