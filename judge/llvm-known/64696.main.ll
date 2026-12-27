target triple = "arm64-apple-macosx14.4.0"

declare i32 @test_vst2_lane_u8(ptr)
declare i32 @printf(ptr, ...)
@fmt = private constant [4 x i8] c"%d\0A\00"
@d1 = global [2 x i64] [i64 1311768467294899695, i64 1393823978347260622]
@d2 = global [16 x i8] c"\01\02\03\04\05\06\07\08\09\0A\0B\0C\0D\0E\0F\10"

define i32 @main() {
  %a = call i32 @test_vst2_lane_u8(ptr @d1)
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %a)
  %b = call i32 @test_vst2_lane_u8(ptr @d2)
  call i32 (ptr, ...) @printf(ptr @fmt, i32 %b)
  ret i32 0
}
