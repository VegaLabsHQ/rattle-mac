; AArch64 SelectionDAG: an isel pattern selects uabdl for (xor (add s, (sub zext a,
; zext b)), s) without checking that s is the sign of that difference.
; https://github.com/llvm/llvm-project/issues/88784
target triple = "arm64-apple-macosx14.4.0"

define <8 x i16> @f(<8 x i8> %0, <8 x i8> %1, <8 x i16> %2) {
  %4 = zext <8 x i8> %0 to <8 x i16>
  %5 = ashr <8 x i16> %2, <i16 15, i16 15, i16 15, i16 15, i16 15, i16 15, i16 15, i16 15>
  %6 = zext <8 x i8> %1 to <8 x i16>
  %7 = sub <8 x i16> %4, %6
  %8 = add <8 x i16> %5, %7
  %9 = xor <8 x i16> %5, %8
  ret <8 x i16> %9
}
