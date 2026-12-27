target triple = "arm64-apple-macosx14.4.0"

declare preserve_mostcc void @f()
declare i32 @printf(ptr, ...)
@g0 = global i64 1000003
@g1 = global i64 2000006
@g2 = global i64 3000009
@g3 = global i64 4000012
@g4 = global i64 5000015
@g5 = global i64 6000018
@g6 = global i64 7000021
@g7 = global i64 8000024
@g8 = global i64 9000027
@g9 = global i64 10000030
@g10 = global i64 11000033
@g11 = global i64 12000036
@g12 = global i64 13000039
@g13 = global i64 14000042
@g14 = global i64 15000045
@g15 = global i64 16000048
@g16 = global i64 17000051
@g17 = global i64 18000054
@g18 = global i64 19000057
@g19 = global i64 20000060
@line = private constant [101 x i8] c"%lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld %lld\0A\00"

define i32 @main() {
  %x0 = load volatile i64, ptr @g0
  %x1 = load volatile i64, ptr @g1
  %x2 = load volatile i64, ptr @g2
  %x3 = load volatile i64, ptr @g3
  %x4 = load volatile i64, ptr @g4
  %x5 = load volatile i64, ptr @g5
  %x6 = load volatile i64, ptr @g6
  %x7 = load volatile i64, ptr @g7
  %x8 = load volatile i64, ptr @g8
  %x9 = load volatile i64, ptr @g9
  %x10 = load volatile i64, ptr @g10
  %x11 = load volatile i64, ptr @g11
  %x12 = load volatile i64, ptr @g12
  %x13 = load volatile i64, ptr @g13
  %x14 = load volatile i64, ptr @g14
  %x15 = load volatile i64, ptr @g15
  %x16 = load volatile i64, ptr @g16
  %x17 = load volatile i64, ptr @g17
  %x18 = load volatile i64, ptr @g18
  %x19 = load volatile i64, ptr @g19
  call preserve_mostcc void @f()
  call i32 (ptr, ...) @printf(ptr @line, i64 %x0, i64 %x1, i64 %x2, i64 %x3, i64 %x4, i64 %x5, i64 %x6, i64 %x7, i64 %x8, i64 %x9, i64 %x10, i64 %x11, i64 %x12, i64 %x13, i64 %x14, i64 %x15, i64 %x16, i64 %x17, i64 %x18, i64 %x19)
  ret i32 0
}
