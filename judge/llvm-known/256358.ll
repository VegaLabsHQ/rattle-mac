; AArch64 instruction selection drops a 64-bit and with 0xffffffff000000ff, so
; the following signed compare sees -1 where the masked value is -4294967041.
; https://github.com/llvm/llvm-project/issues/256358
target triple = "arm64-apple-macosx14.4.0"

define i64 @f(ptr %p, i64 %a, i64 %b) {
  %v = load i8, ptr %p, align 1
  %conv = zext i8 %v to i64
  %sub = add nsw i64 %conv, -1
  %and = and i64 %sub, -4294967041
  %cmp = icmp sgt i64 %and, -2
  %cond = select i1 %cmp, i64 %a, i64 %b
  ret i64 %cond
}
