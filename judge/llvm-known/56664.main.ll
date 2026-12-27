target triple = "arm64-apple-macosx14.4.0"

declare i9 @rotr_zero_shift_guard_swapped(i9, i9)
declare i33 @f(i33)
declare i32 @printf(ptr, ...)
@u = private constant [4 x i8] c"%u\0A\00"
@l = private constant [6 x i8] c"%llu\0A\00"

define void @p9(i9 %a, i9 %b) {
  %r = call i9 @rotr_zero_shift_guard_swapped(i9 %a, i9 %b)
  %z = zext i9 %r to i32
  call i32 (ptr, ...) @printf(ptr @u, i32 %z)
  ret void
}

define void @p33(i33 %a) {
  %r = call i33 @f(i33 %a)
  %z = zext i33 %r to i64
  call i32 (ptr, ...) @printf(ptr @l, i64 %z)
  ret void
}

define i32 @main() {
  call void @p9(i9 50, i9 273)
  call void @p9(i9 50, i9 0)
  call void @p33(i33 4933677476)
  call void @p33(i33 0)
  ret i32 0
}
