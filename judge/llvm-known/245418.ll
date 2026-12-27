; AArch64 instruction selection emits SBFMXri 27,15 (sbfiz) for an i32 ashr by
; 27 of a value narrowed to i16 by sdiv narrowing, shifting left instead of right.
; https://github.com/llvm/llvm-project/issues/245418
target triple = "arm64-apple-macosx14.4.0"

@a = external global [4 x i8], align 1
@out = external global i64, align 8
@trigger = external global i16, align 2

define void @test() {
entry:
  %a1 = load i8, ptr getelementptr inbounds ([4 x i8], ptr @a, i64 0, i64 1), align 1
  %conv1 = sext i8 %a1 to i32
  %div = sdiv i32 -145, %conv1
  %a2 = load i8, ptr getelementptr inbounds ([4 x i8], ptr @a, i64 0, i64 2), align 1
  %conv2 = sext i8 %a2 to i32
  %and = and i32 %div, %conv2
  %shr = ashr i32 %and, 27
  %conv3 = sext i32 %shr to i64
  store i64 %conv3, ptr @out, align 8
  %a0 = load i8, ptr @a, align 1
  %conv4 = sext i8 %a0 to i32
  %a2b = load i8, ptr getelementptr inbounds ([4 x i8], ptr @a, i64 0, i64 2), align 1
  %conv5 = sext i8 %a2b to i32
  %rem = srem i32 %conv4, %conv5
  %rem8 = srem i32 65535, %conv5
  %add = add nsw i32 %rem, %rem8
  %conv9 = trunc i32 %add to i16
  store volatile i16 %conv9, ptr @trigger, align 2
  ret void
}
