; The AArch64 backend (LLVM 11) erases a register copy that also zero-extends
; a 32-bit value, so a stale upper half is passed on as the i64 value.
; https://github.com/llvm/llvm-project/issues/47410
target triple = "arm64-apple-macosx14.4.0"

@b = external global { [3 x i8], i8, i8, i8, i8, i8 }, align 8
@c = external global i64, align 8

declare void @sink(ptr, i64)
declare i8 @d(i32, i32)

define void @f() {
entry:
  %bf.load = load i64, ptr @b, align 8
  %0 = lshr i64 %bf.load, 30
  %sext3 = shl nuw nsw i64 %0, 16
  %sext = trunc i64 %sext3 to i32
  %conv.i = ashr exact i32 %sext, 16
  %conv.i.i = zext i32 %conv.i to i64
  store i64 %conv.i.i, ptr @c, align 8
  tail call void @sink(ptr null, i64 %conv.i.i)
  %call4.i = tail call i8 @d(i32 0, i32 %conv.i)
  ret void
}
