target triple = "arm64-apple-macosx14.4.0"

declare i1 @foo(i32, i8)
declare i32 @printf(ptr, ...)
@line = private constant [4 x i8] c"%u\0A\00"

; The upper half is nonzero so that a truncated value is likely to leave it in x0.
@v0 = global i64 1311768464867721216
@v1 = global i64 1311768464867721217
@v2 = global i64 1311768464867721218
@v3 = global i64 1311768464867721219

define internal void @run(ptr %src, i8 %b) {
  %w = load volatile i64, ptr %src
  %t = trunc i64 %w to i32
  %r = call i1 @foo(i32 %t, i8 %b)
  %z = zext i1 %r to i32
  %p = call i32 (ptr, ...) @printf(ptr @line, i32 %z)
  ret void
}

define i32 @main() {
  call void @run(ptr @v0, i8 0)
  call void @run(ptr @v1, i8 0)
  call void @run(ptr @v2, i8 9)
  call void @run(ptr @v3, i8 0)
  call void @run(ptr @v3, i8 5)
  ret i32 0
}
