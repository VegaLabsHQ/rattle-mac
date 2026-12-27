; AArch64 frame lowering: the stack realignment of an entry block always uses x9 as
; scratch, which preserve_most makes callee-saved; it is not saved, so a value that
; the caller keeps in x9 across the call is destroyed.
; https://github.com/llvm/llvm-project/issues/239453
target triple = "arm64-apple-macosx14.4.0"

define preserve_mostcc void @f() {
  %buf = alloca [128 x i8], align 64
  store volatile i8 1, ptr %buf, align 64
  %last = getelementptr inbounds [128 x i8], ptr %buf, i64 0, i64 127
  store volatile i8 2, ptr %last, align 1
  ret void
}
