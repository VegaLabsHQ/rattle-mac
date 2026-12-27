; AArch64 instruction selection checks that the loaded value of a pre-indexed load has
; zero upper bits but applies that to the updated address, and selects umull for a 64-bit mul.
; https://github.com/llvm/llvm-project/issues/137274
target triple = "arm64-apple-macosx14.4.0"

define i64 @test(ptr %ptr) {
  %base = load i64, ptr %ptr, align 8
  %a = add i64 %base, 8
  %p = inttoptr i64 %a to ptr
  %w = load i32, ptr %p, align 4
  %b = zext i32 %w to i64
  %m = mul i64 %a, %b
  ret i64 %m
}
