target triple = "arm64-apple-macosx14.4.0"

declare i1 @test14(i8)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%u\0A\00"

define i32 @main() {
  %r = call i1 @test14(i8 7)
  %z = zext i1 %r to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %z)
  ret i32 0
}
