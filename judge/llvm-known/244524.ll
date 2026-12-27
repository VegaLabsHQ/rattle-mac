; convertMulToShlAdd lowers a v2i64 multiply by splat INT64_MIN as a shift by 64 (poison),
; so the multiply and its store are deleted. The splat only appears during SelectionDAG.
; https://github.com/llvm/llvm-project/issues/244524
target triple = "arm64-apple-macosx14.4.0"

define void @f(ptr %pa, ptr %po) {
  %a = load <2 x i64>, ptr %pa, align 16
  %c = icmp eq <2 x i64> splat (i64 -9223372036854775808), <i64 1, i64 -9223372036854775808>
  %k = select <2 x i1> %c, <2 x i64> <i64 1, i64 -9223372036854775808>, <2 x i64> splat (i64 -9223372036854775808)
  %m = mul <2 x i64> %a, %k
  store <2 x i64> %m, ptr %po, align 16
  ret void
}
