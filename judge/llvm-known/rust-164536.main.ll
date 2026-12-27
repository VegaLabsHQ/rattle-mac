target triple = "arm64-apple-macosx14.4.0"

; A caller may leave anything in the higher bits of the register, and here it does.
declare i64 @bytes(i32)
declare i64 @plain(i32)
declare i32 @printf(ptr, ...)
@line = private constant [11 x i8] c"%lld %lld\0A\00"

define i32 @main() {
  %a = call i64 @bytes(i32 261)
  %b = call i64 @plain(i32 261)
  %x = call i32 (ptr, ...) @printf(ptr @line, i64 %a, i64 %b)
  %c = call i64 @bytes(i32 -193)
  %d = call i64 @plain(i32 -193)
  %y = call i32 (ptr, ...) @printf(ptr @line, i64 %c, i64 %d)
  ret i32 0
}
