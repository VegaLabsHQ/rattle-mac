target triple = "arm64-apple-macosx14.4.0"

declare i32 @assertsext_sub_1(i1 signext, i32)
declare i32 @g()
declare i32 @h(i1)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%d\0A\00"

define i32 @main() {
  %v1 = call i32 @assertsext_sub_1(i1 signext true, i32 0)
  call i32 (ptr, ...) @printf(ptr @line, i32 %v1)
  %v2 = call i32 @assertsext_sub_1(i1 signext false, i32 0)
  call i32 (ptr, ...) @printf(ptr @line, i32 %v2)
  %v3 = call i32 @assertsext_sub_1(i1 signext true, i32 100)
  call i32 (ptr, ...) @printf(ptr @line, i32 %v3)
  %v4 = call i32 @g()
  call i32 (ptr, ...) @printf(ptr @line, i32 %v4)
  %v5 = call i32 @h(i1 true)
  call i32 (ptr, ...) @printf(ptr @line, i32 %v5)
  %v6 = call i32 @h(i1 false)
  call i32 (ptr, ...) @printf(ptr @line, i32 %v6)
  ret i32 0
}
