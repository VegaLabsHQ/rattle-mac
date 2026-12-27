target triple = "arm64-apple-macosx14.4.0"

declare <8 x i8> @narrow(<16 x i8>, <8 x i8>)
declare <16 x i8> @widen(<8 x i8>, <16 x i8>)
declare <8 x i8> @truncated(<8 x i16>, <8 x i8>)
declare i32 @printf(ptr, ...)
@line8 = private constant [25 x i8] c"%u %u %u %u %u %u %u %u\0A\00"
@line16 = private constant [49 x i8] c"%u %u %u %u %u %u %u %u %u %u %u %u %u %u %u %u\0A\00"

define i32 @main() {
  %v1 = call <8 x i8> @narrow(<16 x i8> <i8 100, i8 101, i8 102, i8 103, i8 104, i8 105, i8 106, i8 107, i8 108, i8 109, i8 110, i8 111, i8 112, i8 113, i8 114, i8 115>, <8 x i8> <i8 15, i8 0, i8 9, i8 8, i8 3, i8 12, i8 1, i8 7>)
  %v2 = extractelement <8 x i8> %v1, i64 0
  %v3 = zext i8 %v2 to i32
  %v4 = extractelement <8 x i8> %v1, i64 1
  %v5 = zext i8 %v4 to i32
  %v6 = extractelement <8 x i8> %v1, i64 2
  %v7 = zext i8 %v6 to i32
  %v8 = extractelement <8 x i8> %v1, i64 3
  %v9 = zext i8 %v8 to i32
  %v10 = extractelement <8 x i8> %v1, i64 4
  %v11 = zext i8 %v10 to i32
  %v12 = extractelement <8 x i8> %v1, i64 5
  %v13 = zext i8 %v12 to i32
  %v14 = extractelement <8 x i8> %v1, i64 6
  %v15 = zext i8 %v14 to i32
  %v16 = extractelement <8 x i8> %v1, i64 7
  %v17 = zext i8 %v16 to i32
  call i32 (ptr, ...) @printf(ptr @line8, i32 %v3, i32 %v5, i32 %v7, i32 %v9, i32 %v11, i32 %v13, i32 %v15, i32 %v17)
  %v18 = call <8 x i8> @narrow(<16 x i8> <i8 100, i8 101, i8 102, i8 103, i8 104, i8 105, i8 106, i8 107, i8 108, i8 109, i8 110, i8 111, i8 112, i8 113, i8 114, i8 115>, <8 x i8> <i8 0, i8 1, i8 2, i8 3, i8 4, i8 5, i8 6, i8 7>)
  %v19 = extractelement <8 x i8> %v18, i64 0
  %v20 = zext i8 %v19 to i32
  %v21 = extractelement <8 x i8> %v18, i64 1
  %v22 = zext i8 %v21 to i32
  %v23 = extractelement <8 x i8> %v18, i64 2
  %v24 = zext i8 %v23 to i32
  %v25 = extractelement <8 x i8> %v18, i64 3
  %v26 = zext i8 %v25 to i32
  %v27 = extractelement <8 x i8> %v18, i64 4
  %v28 = zext i8 %v27 to i32
  %v29 = extractelement <8 x i8> %v18, i64 5
  %v30 = zext i8 %v29 to i32
  %v31 = extractelement <8 x i8> %v18, i64 6
  %v32 = zext i8 %v31 to i32
  %v33 = extractelement <8 x i8> %v18, i64 7
  %v34 = zext i8 %v33 to i32
  call i32 (ptr, ...) @printf(ptr @line8, i32 %v20, i32 %v22, i32 %v24, i32 %v26, i32 %v28, i32 %v30, i32 %v32, i32 %v34)
  %v35 = call <16 x i8> @widen(<8 x i8> <i8 50, i8 53, i8 56, i8 59, i8 62, i8 65, i8 68, i8 71>, <16 x i8> <i8 7, i8 0, i8 6, i8 1, i8 5, i8 2, i8 4, i8 3, i8 3, i8 3, i8 0, i8 7, i8 1, i8 6, i8 2, i8 5>)
  %v36 = extractelement <16 x i8> %v35, i64 0
  %v37 = zext i8 %v36 to i32
  %v38 = extractelement <16 x i8> %v35, i64 1
  %v39 = zext i8 %v38 to i32
  %v40 = extractelement <16 x i8> %v35, i64 2
  %v41 = zext i8 %v40 to i32
  %v42 = extractelement <16 x i8> %v35, i64 3
  %v43 = zext i8 %v42 to i32
  %v44 = extractelement <16 x i8> %v35, i64 4
  %v45 = zext i8 %v44 to i32
  %v46 = extractelement <16 x i8> %v35, i64 5
  %v47 = zext i8 %v46 to i32
  %v48 = extractelement <16 x i8> %v35, i64 6
  %v49 = zext i8 %v48 to i32
  %v50 = extractelement <16 x i8> %v35, i64 7
  %v51 = zext i8 %v50 to i32
  %v52 = extractelement <16 x i8> %v35, i64 8
  %v53 = zext i8 %v52 to i32
  %v54 = extractelement <16 x i8> %v35, i64 9
  %v55 = zext i8 %v54 to i32
  %v56 = extractelement <16 x i8> %v35, i64 10
  %v57 = zext i8 %v56 to i32
  %v58 = extractelement <16 x i8> %v35, i64 11
  %v59 = zext i8 %v58 to i32
  %v60 = extractelement <16 x i8> %v35, i64 12
  %v61 = zext i8 %v60 to i32
  %v62 = extractelement <16 x i8> %v35, i64 13
  %v63 = zext i8 %v62 to i32
  %v64 = extractelement <16 x i8> %v35, i64 14
  %v65 = zext i8 %v64 to i32
  %v66 = extractelement <16 x i8> %v35, i64 15
  %v67 = zext i8 %v66 to i32
  call i32 (ptr, ...) @printf(ptr @line16, i32 %v37, i32 %v39, i32 %v41, i32 %v43, i32 %v45, i32 %v47, i32 %v49, i32 %v51, i32 %v53, i32 %v55, i32 %v57, i32 %v59, i32 %v61, i32 %v63, i32 %v65, i32 %v67)
  %v68 = call <8 x i8> @truncated(<8 x i16> <i16 456, i16 713, i16 970, i16 1227, i16 1484, i16 1741, i16 1998, i16 2255>, <8 x i8> <i8 7, i8 0, i8 6, i8 1, i8 5, i8 2, i8 4, i8 3>)
  %v69 = extractelement <8 x i8> %v68, i64 0
  %v70 = zext i8 %v69 to i32
  %v71 = extractelement <8 x i8> %v68, i64 1
  %v72 = zext i8 %v71 to i32
  %v73 = extractelement <8 x i8> %v68, i64 2
  %v74 = zext i8 %v73 to i32
  %v75 = extractelement <8 x i8> %v68, i64 3
  %v76 = zext i8 %v75 to i32
  %v77 = extractelement <8 x i8> %v68, i64 4
  %v78 = zext i8 %v77 to i32
  %v79 = extractelement <8 x i8> %v68, i64 5
  %v80 = zext i8 %v79 to i32
  %v81 = extractelement <8 x i8> %v68, i64 6
  %v82 = zext i8 %v81 to i32
  %v83 = extractelement <8 x i8> %v68, i64 7
  %v84 = zext i8 %v83 to i32
  call i32 (ptr, ...) @printf(ptr @line8, i32 %v70, i32 %v72, i32 %v74, i32 %v76, i32 %v78, i32 %v80, i32 %v82, i32 %v84)
  ret i32 0
}
