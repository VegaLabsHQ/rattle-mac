target triple = "arm64-apple-macosx14.4.0"

declare <8 x i16> @f(<8 x i8>, <8 x i8>, <8 x i16>)
declare i32 @printf(ptr, ...)
@line = private constant [25 x i8] c"%d %d %d %d %d %d %d %d\0A\00"

define i32 @main() {
  %v1 = call <8 x i16> @f(<8 x i8> <i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0>, <8 x i8> <i8 0, i8 13, i8 0, i8 0, i8 0, i8 0, i8 0, i8 0>, <8 x i16> <i16 0, i16 0, i16 0, i16 0, i16 0, i16 0, i16 0, i16 0>)
  %v2 = extractelement <8 x i16> %v1, i64 0
  %v3 = sext i16 %v2 to i32
  %v4 = extractelement <8 x i16> %v1, i64 1
  %v5 = sext i16 %v4 to i32
  %v6 = extractelement <8 x i16> %v1, i64 2
  %v7 = sext i16 %v6 to i32
  %v8 = extractelement <8 x i16> %v1, i64 3
  %v9 = sext i16 %v8 to i32
  %v10 = extractelement <8 x i16> %v1, i64 4
  %v11 = sext i16 %v10 to i32
  %v12 = extractelement <8 x i16> %v1, i64 5
  %v13 = sext i16 %v12 to i32
  %v14 = extractelement <8 x i16> %v1, i64 6
  %v15 = sext i16 %v14 to i32
  %v16 = extractelement <8 x i16> %v1, i64 7
  %v17 = sext i16 %v16 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %v3, i32 %v5, i32 %v7, i32 %v9, i32 %v11, i32 %v13, i32 %v15, i32 %v17)
  %v18 = call <8 x i16> @f(<8 x i8> <i8 200, i8 0, i8 5, i8 255, i8 1, i8 100, i8 7, i8 9>, <8 x i8> <i8 10, i8 13, i8 5, i8 0, i8 255, i8 101, i8 3, i8 20>, <8 x i16> <i16 0, i16 0, i16 0, i16 0, i16 0, i16 0, i16 0, i16 0>)
  %v19 = extractelement <8 x i16> %v18, i64 0
  %v20 = sext i16 %v19 to i32
  %v21 = extractelement <8 x i16> %v18, i64 1
  %v22 = sext i16 %v21 to i32
  %v23 = extractelement <8 x i16> %v18, i64 2
  %v24 = sext i16 %v23 to i32
  %v25 = extractelement <8 x i16> %v18, i64 3
  %v26 = sext i16 %v25 to i32
  %v27 = extractelement <8 x i16> %v18, i64 4
  %v28 = sext i16 %v27 to i32
  %v29 = extractelement <8 x i16> %v18, i64 5
  %v30 = sext i16 %v29 to i32
  %v31 = extractelement <8 x i16> %v18, i64 6
  %v32 = sext i16 %v31 to i32
  %v33 = extractelement <8 x i16> %v18, i64 7
  %v34 = sext i16 %v33 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %v20, i32 %v22, i32 %v24, i32 %v26, i32 %v28, i32 %v30, i32 %v32, i32 %v34)
  %v35 = call <8 x i16> @f(<8 x i8> <i8 200, i8 0, i8 5, i8 255, i8 1, i8 100, i8 7, i8 9>, <8 x i8> <i8 10, i8 13, i8 5, i8 0, i8 255, i8 101, i8 3, i8 20>, <8 x i16> <i16 -1, i16 0, i16 -32768, i16 5, i16 32767, i16 -2, i16 1, i16 -1>)
  %v36 = extractelement <8 x i16> %v35, i64 0
  %v37 = sext i16 %v36 to i32
  %v38 = extractelement <8 x i16> %v35, i64 1
  %v39 = sext i16 %v38 to i32
  %v40 = extractelement <8 x i16> %v35, i64 2
  %v41 = sext i16 %v40 to i32
  %v42 = extractelement <8 x i16> %v35, i64 3
  %v43 = sext i16 %v42 to i32
  %v44 = extractelement <8 x i16> %v35, i64 4
  %v45 = sext i16 %v44 to i32
  %v46 = extractelement <8 x i16> %v35, i64 5
  %v47 = sext i16 %v46 to i32
  %v48 = extractelement <8 x i16> %v35, i64 6
  %v49 = sext i16 %v48 to i32
  %v50 = extractelement <8 x i16> %v35, i64 7
  %v51 = sext i16 %v50 to i32
  call i32 (ptr, ...) @printf(ptr @line, i32 %v37, i32 %v39, i32 %v41, i32 %v43, i32 %v45, i32 %v47, i32 %v49, i32 %v51)
  ret i32 0
}
