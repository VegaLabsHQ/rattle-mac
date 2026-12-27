target triple = "arm64-apple-macosx14.4.0"

declare void @test(ptr)
declare i32 @printf(ptr, ...)
@d = private constant [21 x i8] c"%08x %08x %08x %08x\0A\00"

define i32 @main() {
  %buf = alloca [4 x i32], align 16
  call void @test(ptr %buf)
  %v = load <4 x i32>, ptr %buf, align 16
  %a = extractelement <4 x i32> %v, i32 0
  %b = extractelement <4 x i32> %v, i32 1
  %c = extractelement <4 x i32> %v, i32 2
  %d4 = extractelement <4 x i32> %v, i32 3
  call i32 (ptr, ...) @printf(ptr @d, i32 %a, i32 %b, i32 %c, i32 %d4)
  ret i32 0
}
