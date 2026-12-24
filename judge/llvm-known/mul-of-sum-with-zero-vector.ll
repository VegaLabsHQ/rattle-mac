; Apple clang 21 (clang-2100.1.1.101) ends with SIGSEGV when it selects instructions for this. LLVM 23.1.1 compiles it.
;
;   clang -O3 -Xclang -disable-llvm-passes -c mul-of-sum-with-zero-vector.ll -o /dev/null
;
; The code generator tries to make x * C + 0 * C of (x + 0) * C. It takes the zero for a constant integer, but here it is a
; vector of zeros whose bits are read as an integer, and AArch64TargetLowering::isMulAddWithConstProfitable reads a null
; pointer. The passes before that would remove such a zero, so this only happens if it is first known to be zero while
; instructions are selected. That was so in main of codegen/quick/tests/vectors/mir-half, with functions that ThinLTO had
; copied there from another module. No wrong code comes of it, since nothing is written.
target triple = "arm64-apple-macosx14.4.0"

define i64 @f(i64 %x) {
  %word = bitcast <8 x i8> zeroinitializer to i64
  %sum = add i64 %x, %word
  %product = mul i64 %sum, -7046029254386353131
  ret i64 %product
}
