; AArch64InstrInfo::getInstSizeInBytes counts each XRay sled as 4 bytes (it is 32), so
; AArch64CompressJumpTables can pick jump table entries that are too small for the real offsets.
; https://github.com/llvm/llvm-project/issues/52712
target triple = "arm64-apple-macosx14.4.0"

declare i32 @g0(i32)
declare i32 @g1(i32)
declare i32 @g2(i32)
declare i32 @g3(i32)
declare i32 @g4(i32)
declare i32 @g5(i32)
declare i32 @g6(i32)
declare i32 @g7(i32)
declare i32 @g8(i32)
declare i32 @g9(i32)
declare i32 @g10(i32)
declare i32 @g11(i32)
declare i32 @g12(i32)
declare i32 @g13(i32)
declare i32 @g14(i32)
declare i32 @g15(i32)
declare i32 @g16(i32)
declare i32 @g17(i32)
declare i32 @g18(i32)
declare i32 @g19(i32)
declare i32 @g20(i32)
declare i32 @g21(i32)
declare i32 @g22(i32)
declare i32 @g23(i32)
declare i32 @g24(i32)
declare i32 @g25(i32)
declare i32 @g26(i32)
declare i32 @g27(i32)
declare i32 @g28(i32)
declare i32 @g29(i32)
declare i32 @g30(i32)
declare i32 @g31(i32)
declare i32 @g32(i32)
declare i32 @g33(i32)
declare i32 @g34(i32)
declare i32 @g35(i32)
declare i32 @g36(i32)
declare i32 @g37(i32)
declare i32 @g38(i32)
declare i32 @g39(i32)
declare i32 @g40(i32)
declare i32 @g41(i32)
declare i32 @g42(i32)
declare i32 @g43(i32)
declare i32 @g44(i32)
declare i32 @g45(i32)
declare i32 @g46(i32)
declare i32 @g47(i32)

define i32 @f(i32 %n, i32 %x) #0 {
entry:
  switch i32 %n, label %def [
    i32 0, label %c0
    i32 1, label %c1
    i32 2, label %c2
    i32 3, label %c3
    i32 4, label %c4
    i32 5, label %c5
    i32 6, label %c6
    i32 7, label %c7
    i32 8, label %c8
    i32 9, label %c9
    i32 10, label %c10
    i32 11, label %c11
    i32 12, label %c12
    i32 13, label %c13
    i32 14, label %c14
    i32 15, label %c15
    i32 16, label %c16
    i32 17, label %c17
    i32 18, label %c18
    i32 19, label %c19
    i32 20, label %c20
    i32 21, label %c21
    i32 22, label %c22
    i32 23, label %c23
    i32 24, label %c24
    i32 25, label %c25
    i32 26, label %c26
    i32 27, label %c27
    i32 28, label %c28
    i32 29, label %c29
    i32 30, label %c30
    i32 31, label %c31
    i32 32, label %c32
    i32 33, label %c33
    i32 34, label %c34
    i32 35, label %c35
    i32 36, label %c36
    i32 37, label %c37
    i32 38, label %c38
    i32 39, label %c39
    i32 40, label %c40
    i32 41, label %c41
    i32 42, label %c42
    i32 43, label %c43
    i32 44, label %c44
    i32 45, label %c45
    i32 46, label %c46
    i32 47, label %c47
  ]
c0:
  %r0 = tail call i32 @g0(i32 %x)
  ret i32 %r0
c1:
  %r1 = tail call i32 @g1(i32 %x)
  ret i32 %r1
c2:
  %r2 = tail call i32 @g2(i32 %x)
  ret i32 %r2
c3:
  %r3 = tail call i32 @g3(i32 %x)
  ret i32 %r3
c4:
  %r4 = tail call i32 @g4(i32 %x)
  ret i32 %r4
c5:
  %r5 = tail call i32 @g5(i32 %x)
  ret i32 %r5
c6:
  %r6 = tail call i32 @g6(i32 %x)
  ret i32 %r6
c7:
  %r7 = tail call i32 @g7(i32 %x)
  ret i32 %r7
c8:
  %r8 = tail call i32 @g8(i32 %x)
  ret i32 %r8
c9:
  %r9 = tail call i32 @g9(i32 %x)
  ret i32 %r9
c10:
  %r10 = tail call i32 @g10(i32 %x)
  ret i32 %r10
c11:
  %r11 = tail call i32 @g11(i32 %x)
  ret i32 %r11
c12:
  %r12 = tail call i32 @g12(i32 %x)
  ret i32 %r12
c13:
  %r13 = tail call i32 @g13(i32 %x)
  ret i32 %r13
c14:
  %r14 = tail call i32 @g14(i32 %x)
  ret i32 %r14
c15:
  %r15 = tail call i32 @g15(i32 %x)
  ret i32 %r15
c16:
  %r16 = tail call i32 @g16(i32 %x)
  ret i32 %r16
c17:
  %r17 = tail call i32 @g17(i32 %x)
  ret i32 %r17
c18:
  %r18 = tail call i32 @g18(i32 %x)
  ret i32 %r18
c19:
  %r19 = tail call i32 @g19(i32 %x)
  ret i32 %r19
c20:
  %r20 = tail call i32 @g20(i32 %x)
  ret i32 %r20
c21:
  %r21 = tail call i32 @g21(i32 %x)
  ret i32 %r21
c22:
  %r22 = tail call i32 @g22(i32 %x)
  ret i32 %r22
c23:
  %r23 = tail call i32 @g23(i32 %x)
  ret i32 %r23
c24:
  %r24 = tail call i32 @g24(i32 %x)
  ret i32 %r24
c25:
  %r25 = tail call i32 @g25(i32 %x)
  ret i32 %r25
c26:
  %r26 = tail call i32 @g26(i32 %x)
  ret i32 %r26
c27:
  %r27 = tail call i32 @g27(i32 %x)
  ret i32 %r27
c28:
  %r28 = tail call i32 @g28(i32 %x)
  ret i32 %r28
c29:
  %r29 = tail call i32 @g29(i32 %x)
  ret i32 %r29
c30:
  %r30 = tail call i32 @g30(i32 %x)
  ret i32 %r30
c31:
  %r31 = tail call i32 @g31(i32 %x)
  ret i32 %r31
c32:
  %r32 = tail call i32 @g32(i32 %x)
  ret i32 %r32
c33:
  %r33 = tail call i32 @g33(i32 %x)
  ret i32 %r33
c34:
  %r34 = tail call i32 @g34(i32 %x)
  ret i32 %r34
c35:
  %r35 = tail call i32 @g35(i32 %x)
  ret i32 %r35
c36:
  %r36 = tail call i32 @g36(i32 %x)
  ret i32 %r36
c37:
  %r37 = tail call i32 @g37(i32 %x)
  ret i32 %r37
c38:
  %r38 = tail call i32 @g38(i32 %x)
  ret i32 %r38
c39:
  %r39 = tail call i32 @g39(i32 %x)
  ret i32 %r39
c40:
  %r40 = tail call i32 @g40(i32 %x)
  ret i32 %r40
c41:
  %r41 = tail call i32 @g41(i32 %x)
  ret i32 %r41
c42:
  %r42 = tail call i32 @g42(i32 %x)
  ret i32 %r42
c43:
  %r43 = tail call i32 @g43(i32 %x)
  ret i32 %r43
c44:
  %r44 = tail call i32 @g44(i32 %x)
  ret i32 %r44
c45:
  %r45 = tail call i32 @g45(i32 %x)
  ret i32 %r45
c46:
  %r46 = tail call i32 @g46(i32 %x)
  ret i32 %r46
c47:
  %r47 = tail call i32 @g47(i32 %x)
  ret i32 %r47
def:
  ret i32 -1
}

attributes #0 = { "function-instrument"="xray-always" }
