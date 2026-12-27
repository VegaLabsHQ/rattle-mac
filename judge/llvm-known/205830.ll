; AArch64 FastISel assumes a signext argument is already sign-extended to 64 bits
; and drops the sext to i64.
; https://github.com/llvm/llvm-project/issues/205830
target triple = "arm64-apple-macosx14.4.0"

@sink = global i64 0, align 8

define void @test(i8 signext %val) {
  %conv = sext i8 %val to i64
  store volatile i64 %conv, ptr @sink, align 8
  ret void
}

define void @test16(i16 signext %val) {
  %conv = sext i16 %val to i64
  store volatile i64 %conv, ptr @sink, align 8
  ret void
}
