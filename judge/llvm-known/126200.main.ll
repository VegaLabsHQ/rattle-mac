target triple = "arm64-apple-macosx14.4.0"

declare void @set_aa(i32)
declare i32 @get_aa()
declare i32 @printf(ptr, ...)
@fmt = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %a = call i32 @get_aa()
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %a)
  call void @set_aa(i32 42)
  %b = call i32 @get_aa()
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %b)
  ret i32 0
}
