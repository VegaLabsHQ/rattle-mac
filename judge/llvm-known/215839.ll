; The AArch64 backend (isEquivalentMaskless) drops the 16-bit mask of add + compare
; although the loaded value is sign-extended, so the comparison is wrong.
; Hand-written core of the C reproducer of the report.
; https://github.com/llvm/llvm-project/issues/215839
target triple = "arm64-apple-macosx14.4.0"

define i32 @case_eq(ptr %p, ptr %sx) {
  %v = load i16, ptr %p, align 2
  %s = sext i16 %v to i32
  store i32 %s, ptr %sx, align 4
  %a = add i16 %v, -28618
  %c = icmp eq i16 %a, 9878
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @case_ult(ptr %p, ptr %sx) {
  %v = load i16, ptr %p, align 2
  %s = sext i16 %v to i32
  store i32 %s, ptr %sx, align 4
  %a = add i16 %v, -28618
  %c = icmp ult i16 %a, 9879
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @case_switch(ptr %p, ptr %sx, ptr %sum) {
entry:
  %v = load i16, ptr %p, align 2
  %s = sext i16 %v to i32
  store i32 %s, ptr %sx, align 4
  %a = add i16 %v, -28618
  store i16 %a, ptr %sum, align 2
  switch i16 %a, label %other [
    i16 9878, label %first
    i16 26065, label %second
  ]

first:
  ret i32 1

second:
  ret i32 2

other:
  ret i32 0
}
