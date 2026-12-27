target triple = "arm64-apple-macosx14.4.0"

declare void @vadd(ptr, ptr, ptr)
declare i32 @printf(ptr, ...)
@a0 = global [8 x i16] [i16 16266, i16 16272, i16 16279, i16 16284, i16 16290, i16 16296, i16 16303, i16 16308], align 16
@b0 = global [8 x i16] [i16 16289, i16 16287, i16 16284, i16 16283, i16 16281, i16 16279, i16 16276, i16 16275], align 16
@a1 = global [8 x i16] [i16 16266, i16 16273, i16 16279, i16 16285, i16 16290, i16 16297, i16 16303, i16 16309], align 16
@b1 = global [8 x i16] [i16 16287, i16 16284, i16 16282, i16 16280, i16 16279, i16 16276, i16 16274, i16 16272], align 16
@a2 = global [8 x i16] [i16 16266, i16 16272, i16 16279, i16 16284, i16 16290, i16 16296, i16 16303, i16 16308], align 16
@b2 = global [8 x i16] [i16 16287, i16 16285, i16 16282, i16 16281, i16 16279, i16 16277, i16 16274, i16 16273], align 16
@a3 = global [8 x i16] [i16 16266, i16 16273, i16 16279, i16 16285, i16 16290, i16 16297, i16 16303, i16 16309], align 16
@b3 = global [8 x i16] [i16 16289, i16 16286, i16 16284, i16 16282, i16 16281, i16 16278, i16 16276, i16 16274], align 16
@d = private constant [41 x i8] c"%04x %04x %04x %04x %04x %04x %04x %04x\0A\00"

define internal void @show(ptr %p) {
  %g0 = getelementptr inbounds i16, ptr %p, i64 0
  %v0 = load i16, ptr %g0, align 2
  %z0 = zext i16 %v0 to i32
  %g1 = getelementptr inbounds i16, ptr %p, i64 1
  %v1 = load i16, ptr %g1, align 2
  %z1 = zext i16 %v1 to i32
  %g2 = getelementptr inbounds i16, ptr %p, i64 2
  %v2 = load i16, ptr %g2, align 2
  %z2 = zext i16 %v2 to i32
  %g3 = getelementptr inbounds i16, ptr %p, i64 3
  %v3 = load i16, ptr %g3, align 2
  %z3 = zext i16 %v3 to i32
  %g4 = getelementptr inbounds i16, ptr %p, i64 4
  %v4 = load i16, ptr %g4, align 2
  %z4 = zext i16 %v4 to i32
  %g5 = getelementptr inbounds i16, ptr %p, i64 5
  %v5 = load i16, ptr %g5, align 2
  %z5 = zext i16 %v5 to i32
  %g6 = getelementptr inbounds i16, ptr %p, i64 6
  %v6 = load i16, ptr %g6, align 2
  %z6 = zext i16 %v6 to i32
  %g7 = getelementptr inbounds i16, ptr %p, i64 7
  %v7 = load i16, ptr %g7, align 2
  %z7 = zext i16 %v7 to i32
  call i32 (ptr, ...) @printf(ptr @d, i32 %z0, i32 %z1, i32 %z2, i32 %z3, i32 %z4, i32 %z5, i32 %z6, i32 %z7)
  ret void
}

define i32 @main() {
  %out = alloca [8 x i16], align 16
  call void @vadd(ptr %out, ptr @a0, ptr @b0)
  call void @show(ptr %out)
  call void @vadd(ptr %out, ptr @a1, ptr @b1)
  call void @show(ptr %out)
  call void @vadd(ptr %out, ptr @a2, ptr @b2)
  call void @show(ptr %out)
  call void @vadd(ptr %out, ptr @a3, ptr @b3)
  call void @show(ptr %out)
  ret i32 0
}
