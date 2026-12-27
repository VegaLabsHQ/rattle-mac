target triple = "arm64-apple-macosx14.4.0"

@a = global [4 x i8] c"\0C\0C\0C\0C", align 1
@out = global i64 0, align 8
@trigger = global i16 0, align 2
@line = private constant [9 x i8] c"%lld %d\0A\00"

declare void @test()
declare i32 @printf(ptr, ...)

define void @run() {
  call void @test()
  %o = load i64, ptr @out, align 8
  %t = load volatile i16, ptr @trigger, align 2
  %tz = sext i16 %t to i32
  %r = call i32 (ptr, ...) @printf(ptr @line, i64 %o, i32 %tz)
  ret void
}

define i32 @main() {
  call void @run()
  store [4 x i8] c"\0C\0C\FF\0C", ptr @a, align 1
  call void @run()
  store [4 x i8] c"\64\05\7F\05", ptr @a, align 1
  call void @run()
  ret i32 0
}
