target triple = "arm64-apple-macosx14.4.0"

@sink = external global i64
declare void @test(i8 signext)
declare void @test16(i16 signext)
declare i32 @printf(ptr, ...)
@fmt = private constant [6 x i8] c"%lld\0A\00"

define void @show() {
  %v = load volatile i64, ptr @sink, align 8
  call i32 (ptr, ...) @printf(ptr @fmt, i64 %v)
  ret void
}

define i32 @main() {
  call void @test(i8 signext -1)
  call void @show()
  call void @test(i8 signext 100)
  call void @show()
  call void @test16(i16 signext -2)
  call void @show()
  ret i32 0
}
