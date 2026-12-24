# 크래시 보고서와 프로파일러의 함수 이름과 줄

프로그램이 멈췄을 때 macOS 가 쓰는 크래시 보고서 (`.ips`), 주소를 이름으로 바꾸는 `atos`, Instruments 의 Time Profiler 가 우리 함수를 이름으로, 알 수 있는 곳은 소스의 줄까지 보여 주는지 확인한다.

```
node probes/crash/run.ts            # 아래 넷을 모두 한다
node probes/crash/run.ts deep       # 다섯 단계 깊은 실패의 .ips 에 모든 함수가 부른 순서대로 있다 (개발용, 출시용)
node probes/crash/run.ts lines      # 실패하는 검사 50개를 atos 가 소스의 표시와 같은 파일과 줄로 찾는다 (개발용, 출시용)
node probes/crash/run.ts strip      # 심볼을 지운 실행 파일과 .dSYM 으로 위의 둘을 다시 한다
node probes/crash/run.ts profile    # Time Profiler 로 5초를 기록하고 함수의 이름을 찾는다. 심볼을 지우고 .dSYM 만 있을 때도 한다
```

앞의 셋은 검사 명령의 항목 `crash` 다 (`judge/README.md`). `lines` 의 소스에서 `// FAILS 이름` 은 그 검사가 실패하는 줄이고, `// UNKNOWN 이름` 은 MIR 에 위치가 없어 함수의 이름만 나와야 하는 곳이다. 프로그램이 출력하는 `panicked at` 의 줄은 공식 컴파일러가 넣은 값이라, 표시와 `atos` 를 이 값과도 비교한다.

## 크래시를 읽는 방법

1. `vrc build --release --dsym` 으로 빌드한다. 실행 파일 옆에 `이름.dSYM` 이 생긴다. `--dsym` 은 실행 파일을 바꾸지 않으므로, 이미 나눠 준 프로그램도 같은 컴파일러와 소스로 다시 빌드하면 맞는 `.dSYM` 을 얻는다.
2. `.ips` 에는 언제나 함수의 이름이 있다. `.dSYM` 을 macOS 가 찾으면 (Spotlight 의 색인이나 같은 폴더) 줄과 인라인된 함수도 있다.
3. 직접 찾을 때는 `.ips` 의 `imageOffset` 을 쓴다. 가장 안쪽 프레임이 아니면 부른 명령의 다음 주소이므로 4 를 뺀다.

   ```
   xcrun atos -o 이름.dSYM -arch arm64 -offset -i -fullPath 0x21f0
   ```

이름은 `f0b122d750809bbc.crash_deep::fifth` 처럼 심볼 그대로다. 앞의 16자리는 같은 함수의 제네릭 사본을 구별하는 해시다. `::` 와 공백이 있는 이름을 `atos`, `.ips`, Instruments 가 모두 그대로 보여 준다.

## 줄이 있는 곳과 없는 곳

MIR 에는 줄 정보가 따로 없다. 패닉 메시지에 넣으려고 공식 컴파일러가 남긴 위치만 있다. 그래서 줄은 실패할 수 있는 곳에만 있고, 나머지 명령은 줄 0 (해당하는 줄이 없다는 뜻) 이다. 바로 앞의 줄을 빌려 쓰지 않는다. 틀린 줄보다 함수의 이름만 있는 것이 낫기 때문이다.

| 곳 | 줄 |
|---|---|
| 인덱스, 오버플로를 검사하는 산술, 나눗셈, 시프트, `#[track_caller]` 함수 (`unwrap`, `expect`, `RefCell::borrow_mut`, `panic!` 등) 의 호출 | 있다 |
| 그 밖의 호출. 그래서 보고서의 바깥쪽 프레임은 대부분 이름만 있다 | 없다 |
| 128비트 정수의 연산, `VecDeque` 와 `HashMap` 의 인덱스. 라이브러리의 보통 함수라서 부른 곳을 모른다 | 없다 |
| `#[track_caller]` 함수 안에서 다른 `#[track_caller]` 함수를 부르는 곳. 자기를 부른 곳의 위치를 넘긴다 | 없다 |

위치가 있는지는 crate 마다 정해진다.

- 루트 모듈이 Rust 방언 (`.rs` 이거나 `#![dialect(Rust)]` 가 있는 `.rt`) 이고 루트의 `main` 에 계약이 없으면 있다. 그런 crate 안에서는 보통 Rattle 인 `.rt` 모듈의 위치도 있다.
- 루트까지 보통 Rattle 인 crate (표준 라이브러리도 그렇다) 와 `main` 에 계약을 쓴 프로그램 crate 에는 없다. 이름만 나오고, 파일 이름 대신 crate 의 이름이 나온다.
- 이 줄까지 보여 주는 일은 아직 하지 않았다.

함수가 시작하는 줄도 MIR 에 없다. 대신 그 함수에서 아는 가장 작은 줄을 쓰고, 아는 줄이 없으면 0 을 쓴다. 줄이 0 이면 함께 나오는 파일 이름은 뜻이 없다.

## 이름과 줄을 지키려고 정한 것

| 한 것 | 하지 않으면 |
|---|---|
| 개발용 빌드의 clang 에 `-mno-outline` (`vrc/config/profile.json`) | Apple 의 clang 이 `-O1` 에서 여러 함수의 같은 명령을 이름 없는 함수 `OUTLINED_FUNCTION_0` 으로 옮긴다. 200,000줄 샘플에서 그런 호출 4,887개 가운데 2,388개의 줄이 없어졌다 |
| 돌아오지 않는 함수에 `nomerge` (`translate/src/emit.rs`) | LLVM 이 실패하는 호출 여럿을 하나로 합쳐 어느 것이었는지 알 수 없다. 샘플의 출시용 빌드에서 두 곳의 줄이 없어졌다 |
| `rattle_main` 이 `main` 을 `noinline` 으로 부른다 | LLVM 이 출시용 빌드에서 `main` 을 소스가 없는 함수에 넣고, 거기에 인라인된 모든 코드의 이름과 줄을 버린다 |

## 함정

- Instruments 는 `~/Desktop` 처럼 macOS 가 보호하는 폴더에 있는 프로그램의 샘플을 기록하지 않는다. 오류는 없고 결과가 비어 있다. `profile` 은 프로그램을 임시 폴더로 옮겨 기록한다.
- 배경 세션에서 `lldb` 와 `atos -p` 는 멈춘다. `atos -o` 를 쓴다.
- macOS 는 이름이 같은 프로그램의 크래시 보고서를 25개까지 쓰고, 그 뒤 몇 시간 동안 거의 쓰지 않는다. 지운 보고서도 센다. 그래서 `deep` 과 `strip` 은 실행마다 이름이 다른 사본을 실패하게 한다.
- `deep` 과 `strip` 은 진짜 크래시 보고서를 만들고, 읽은 뒤 `build/crash/` 로 옮긴다. `lines` 는 보고서를 만들지 않는다. `catch.c` 가 실패한 프로그램 안에서 프레임의 주소를 출력한다.
