; The AArch64 backend (SelectionDAG) folds a signed compare with a MOVI constant into
; a compare with zero although the lane width of the MOVI differs from that of the compare.
; https://github.com/llvm/llvm-project/issues/75822
target triple = "arm64-apple-macosx14.4.0"

define <16 x i1> @do_stuff(<16 x i8> %0) {
entry:
  %cmp = icmp slt <16 x i8> %0, <i8 1, i8 0, i8 0, i8 0, i8 1, i8 0, i8 0, i8 0, i8 1, i8 0, i8 0, i8 0, i8 1, i8 0, i8 0, i8 0>
  ret <16 x i1> %cmp
}

define <8 x i1> @lanes16(<8 x i16> %0) {
entry:
  %cmp = icmp slt <8 x i16> %0, <i16 1, i16 0, i16 1, i16 0, i16 1, i16 0, i16 1, i16 0>
  ret <8 x i1> %cmp
}

define <4 x i1> @lanes32(<4 x i32> %0) {
entry:
  %cmp = icmp slt <4 x i32> %0, <i32 16843009, i32 16843009, i32 16843009, i32 16843009>
  ret <4 x i1> %cmp
}
