target triple = "arm64-apple-macosx14.4.0"

@b = global { [3 x i8], i8, i8, i8, i8, i8 } { [3 x i8] zeroinitializer, i8 -64, i8 74, i8 -9, i8 -1, i8 7 }, align 8
@c = global i64 0, align 8
@sinkfmt = private constant [11 x i8] c"sink %lld\0A\00"
@dfmt = private constant [9 x i8] c"d %d %d\0A\00"
@cfmt = private constant [8 x i8] c"c %lld\0A\00"

declare void @f()
declare i32 @printf(ptr, ...)

define void @sink(ptr %p, i64 %v) {
  %r = call i32 (ptr, ...) @printf(ptr @sinkfmt, i64 %v)
  ret void
}

define i8 @d(i32 %x, i32 %y) {
  %r = call i32 (ptr, ...) @printf(ptr @dfmt, i32 %x, i32 %y)
  ret i8 0
}

define i32 @main() {
  call void @f()
  %v0 = load i64, ptr @c, align 8
  %r0 = call i32 (ptr, ...) @printf(ptr @cfmt, i64 %v0)
  store i64 5368709120, ptr @b, align 8
  call void @f()
  %v1 = load i64, ptr @c, align 8
  %r1 = call i32 (ptr, ...) @printf(ptr @cfmt, i64 %v1)
  ret i32 0
}
