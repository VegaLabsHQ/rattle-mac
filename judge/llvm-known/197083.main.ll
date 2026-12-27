target triple = "arm64-apple-macosx14.4.0"

declare half @s32_to_f16(i32)
declare half @u32_to_f16(i32)
declare half @s64_to_f16(i64)
declare half @u64_to_f16(i64)
declare i32 @f16_to_s32(half)
declare i32 @f16_to_u32(half)
declare i64 @f16_to_s64(half)
declare i64 @f16_to_u64(half)
declare i32 @printf(ptr, ...)
@hex = private constant [4 x i8] c"%x\0A\00"
@dec = private constant [6 x i8] c"%lld\0A\00"

define i32 @main() {
  %h0 = call half @s32_to_f16(i32 65536)
  %b0 = bitcast half %h0 to i16
  %z0 = zext i16 %b0 to i32
  %p0 = call i32 (ptr, ...) @printf(ptr @hex, i32 %z0)
  %h1 = call half @s32_to_f16(i32 -98304)
  %b1 = bitcast half %h1 to i16
  %z1 = zext i16 %b1 to i32
  %p1 = call i32 (ptr, ...) @printf(ptr @hex, i32 %z1)
  %h2 = call half @u32_to_f16(i32 98304)
  %b2 = bitcast half %h2 to i16
  %z2 = zext i16 %b2 to i32
  %p2 = call i32 (ptr, ...) @printf(ptr @hex, i32 %z2)
  %h3 = call half @s64_to_f16(i64 65536)
  %b3 = bitcast half %h3 to i16
  %z3 = zext i16 %b3 to i32
  %p3 = call i32 (ptr, ...) @printf(ptr @hex, i32 %z3)
  %h4 = call half @u64_to_f16(i64 98304)
  %b4 = bitcast half %h4 to i16
  %z4 = zext i16 %b4 to i32
  %p4 = call i32 (ptr, ...) @printf(ptr @hex, i32 %z4)
  %r5 = call i32 @f16_to_s32(half 0xH63D0)
  %w5 = sext i32 %r5 to i64
  %p5 = call i32 (ptr, ...) @printf(ptr @dec, i64 %w5)
  %r6 = call i32 @f16_to_s32(half 0xHE3D0)
  %w6 = sext i32 %r6 to i64
  %p6 = call i32 (ptr, ...) @printf(ptr @dec, i64 %w6)
  %r7 = call i32 @f16_to_u32(half 0xH63D0)
  %w7 = zext i32 %r7 to i64
  %p7 = call i32 (ptr, ...) @printf(ptr @dec, i64 %w7)
  %r8 = call i64 @f16_to_s64(half 0xH63D0)
  %p8 = call i32 (ptr, ...) @printf(ptr @dec, i64 %r8)
  %r9 = call i64 @f16_to_u64(half 0xH63D0)
  %p9 = call i32 (ptr, ...) @printf(ptr @dec, i64 %r9)
  ret i32 0
}
