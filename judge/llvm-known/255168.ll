; AArch64 ReconstructShuffleWithRuntimeMask: element-wise table lookups whose table
; type differs from the result type are lowered to tbl with a bogus mrs as the
; table.
; https://github.com/llvm/llvm-project/issues/255168
target triple = "arm64-apple-macosx14.4.0"

define <8 x i8> @narrow(<16 x i8> %table, <8 x i8> %indexes) {
  %i0 = extractelement <8 x i8> %indexes, i64 0
  %e0 = extractelement <16 x i8> %table, i8 %i0
  %r0 = insertelement <8 x i8> poison, i8 %e0, i64 0
  %i1 = extractelement <8 x i8> %indexes, i64 1
  %e1 = extractelement <16 x i8> %table, i8 %i1
  %r1 = insertelement <8 x i8> %r0, i8 %e1, i64 1
  %i2 = extractelement <8 x i8> %indexes, i64 2
  %e2 = extractelement <16 x i8> %table, i8 %i2
  %r2 = insertelement <8 x i8> %r1, i8 %e2, i64 2
  %i3 = extractelement <8 x i8> %indexes, i64 3
  %e3 = extractelement <16 x i8> %table, i8 %i3
  %r3 = insertelement <8 x i8> %r2, i8 %e3, i64 3
  %i4 = extractelement <8 x i8> %indexes, i64 4
  %e4 = extractelement <16 x i8> %table, i8 %i4
  %r4 = insertelement <8 x i8> %r3, i8 %e4, i64 4
  %i5 = extractelement <8 x i8> %indexes, i64 5
  %e5 = extractelement <16 x i8> %table, i8 %i5
  %r5 = insertelement <8 x i8> %r4, i8 %e5, i64 5
  %i6 = extractelement <8 x i8> %indexes, i64 6
  %e6 = extractelement <16 x i8> %table, i8 %i6
  %r6 = insertelement <8 x i8> %r5, i8 %e6, i64 6
  %i7 = extractelement <8 x i8> %indexes, i64 7
  %e7 = extractelement <16 x i8> %table, i8 %i7
  %r7 = insertelement <8 x i8> %r6, i8 %e7, i64 7
  ret <8 x i8> %r7
}

define <16 x i8> @widen(<8 x i8> %table, <16 x i8> %indexes) {
  %i0 = extractelement <16 x i8> %indexes, i64 0
  %e0 = extractelement <8 x i8> %table, i8 %i0
  %r0 = insertelement <16 x i8> poison, i8 %e0, i64 0
  %i1 = extractelement <16 x i8> %indexes, i64 1
  %e1 = extractelement <8 x i8> %table, i8 %i1
  %r1 = insertelement <16 x i8> %r0, i8 %e1, i64 1
  %i2 = extractelement <16 x i8> %indexes, i64 2
  %e2 = extractelement <8 x i8> %table, i8 %i2
  %r2 = insertelement <16 x i8> %r1, i8 %e2, i64 2
  %i3 = extractelement <16 x i8> %indexes, i64 3
  %e3 = extractelement <8 x i8> %table, i8 %i3
  %r3 = insertelement <16 x i8> %r2, i8 %e3, i64 3
  %i4 = extractelement <16 x i8> %indexes, i64 4
  %e4 = extractelement <8 x i8> %table, i8 %i4
  %r4 = insertelement <16 x i8> %r3, i8 %e4, i64 4
  %i5 = extractelement <16 x i8> %indexes, i64 5
  %e5 = extractelement <8 x i8> %table, i8 %i5
  %r5 = insertelement <16 x i8> %r4, i8 %e5, i64 5
  %i6 = extractelement <16 x i8> %indexes, i64 6
  %e6 = extractelement <8 x i8> %table, i8 %i6
  %r6 = insertelement <16 x i8> %r5, i8 %e6, i64 6
  %i7 = extractelement <16 x i8> %indexes, i64 7
  %e7 = extractelement <8 x i8> %table, i8 %i7
  %r7 = insertelement <16 x i8> %r6, i8 %e7, i64 7
  %i8 = extractelement <16 x i8> %indexes, i64 8
  %e8 = extractelement <8 x i8> %table, i8 %i8
  %r8 = insertelement <16 x i8> %r7, i8 %e8, i64 8
  %i9 = extractelement <16 x i8> %indexes, i64 9
  %e9 = extractelement <8 x i8> %table, i8 %i9
  %r9 = insertelement <16 x i8> %r8, i8 %e9, i64 9
  %i10 = extractelement <16 x i8> %indexes, i64 10
  %e10 = extractelement <8 x i8> %table, i8 %i10
  %r10 = insertelement <16 x i8> %r9, i8 %e10, i64 10
  %i11 = extractelement <16 x i8> %indexes, i64 11
  %e11 = extractelement <8 x i8> %table, i8 %i11
  %r11 = insertelement <16 x i8> %r10, i8 %e11, i64 11
  %i12 = extractelement <16 x i8> %indexes, i64 12
  %e12 = extractelement <8 x i8> %table, i8 %i12
  %r12 = insertelement <16 x i8> %r11, i8 %e12, i64 12
  %i13 = extractelement <16 x i8> %indexes, i64 13
  %e13 = extractelement <8 x i8> %table, i8 %i13
  %r13 = insertelement <16 x i8> %r12, i8 %e13, i64 13
  %i14 = extractelement <16 x i8> %indexes, i64 14
  %e14 = extractelement <8 x i8> %table, i8 %i14
  %r14 = insertelement <16 x i8> %r13, i8 %e14, i64 14
  %i15 = extractelement <16 x i8> %indexes, i64 15
  %e15 = extractelement <8 x i8> %table, i8 %i15
  %r15 = insertelement <16 x i8> %r14, i8 %e15, i64 15
  ret <16 x i8> %r15
}

define <8 x i8> @truncated(<8 x i16> %table, <8 x i8> %indexes) {
  %i0 = extractelement <8 x i8> %indexes, i64 0
  %e0 = extractelement <8 x i16> %table, i8 %i0
  %t0 = trunc i16 %e0 to i8
  %r0 = insertelement <8 x i8> poison, i8 %t0, i64 0
  %i1 = extractelement <8 x i8> %indexes, i64 1
  %e1 = extractelement <8 x i16> %table, i8 %i1
  %t1 = trunc i16 %e1 to i8
  %r1 = insertelement <8 x i8> %r0, i8 %t1, i64 1
  %i2 = extractelement <8 x i8> %indexes, i64 2
  %e2 = extractelement <8 x i16> %table, i8 %i2
  %t2 = trunc i16 %e2 to i8
  %r2 = insertelement <8 x i8> %r1, i8 %t2, i64 2
  %i3 = extractelement <8 x i8> %indexes, i64 3
  %e3 = extractelement <8 x i16> %table, i8 %i3
  %t3 = trunc i16 %e3 to i8
  %r3 = insertelement <8 x i8> %r2, i8 %t3, i64 3
  %i4 = extractelement <8 x i8> %indexes, i64 4
  %e4 = extractelement <8 x i16> %table, i8 %i4
  %t4 = trunc i16 %e4 to i8
  %r4 = insertelement <8 x i8> %r3, i8 %t4, i64 4
  %i5 = extractelement <8 x i8> %indexes, i64 5
  %e5 = extractelement <8 x i16> %table, i8 %i5
  %t5 = trunc i16 %e5 to i8
  %r5 = insertelement <8 x i8> %r4, i8 %t5, i64 5
  %i6 = extractelement <8 x i8> %indexes, i64 6
  %e6 = extractelement <8 x i16> %table, i8 %i6
  %t6 = trunc i16 %e6 to i8
  %r6 = insertelement <8 x i8> %r5, i8 %t6, i64 6
  %i7 = extractelement <8 x i8> %indexes, i64 7
  %e7 = extractelement <8 x i16> %table, i8 %i7
  %t7 = trunc i16 %e7 to i8
  %r7 = insertelement <8 x i8> %r6, i8 %t7, i64 7
  ret <8 x i8> %r7
}
