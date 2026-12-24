# vectors

공식 저장소의 코드 생성기 테스트를 ARM64 에서 돌려 번역기, 런타임, clang 을 함께 판정한다. 공식 `compiler/backend` 아래에는 실행 파일을 만들고, 그것이 무엇을 출력하고 어떻게 끝나야 하는지 (`runs/<이름>.stdout`, `.status`, `.stdin`) 적어 둔 테스트가 폴더 40개, 실행 파일 414개 있다. 원래는 x86-64 실행 파일을 만드는 테스트다. 여기서는 같은 테스트가 프로그램의 MIR 을 쓰게 하고, 우리 번역기와 clang 으로 실행 파일을 만들어 같은 기댓값과 비교한다.

```
node judge/vectors/run.ts --programs all                            # 모두. 하나라도 다르면 종료 코드가 1 이다
node judge/vectors/run.ts --programs vectors                        # 벡터 연산의 프로그램 26개만
node judge/vectors/run.ts --programs codegen/quick/tests/runs --levels O1   # 테스트 하나만, 한 방법으로
node judge/vectors/run.ts --count                                   # 공식 트리에서 센 414개와 판정하는 것의 목록이 맞는지
node judge/vectors/run.ts --write                                   # 테스트를 다시 빌드해 프로그램이 programs.json 과 같은지
node judge/vectors/run.ts --pin                                     # 패치를 고친 뒤에 programs.json 을 다시 쓴다
node judge/vectors/run.ts --planted                                 # 번역기에 넣은 오류 둘 (셔플 인덱스, 스택 정렬) 을 찾는지
```

컴파일하는 방법 셋 (`O1`, `O3`, `llvm-O3`) 과, 프로그램마다 스택을 0x00 과 0xA5 로 채워 두 번 돌리는 것은 `judge/mir/README.md` 와 같다. 셋 모두 출력은 바이트까지, 종료 상태는 그대로 공식 기댓값과 같아야 하므로 서로도 같다.

가장 큰 부분은 `codegen/optimizing/tests/vectors` 다. 벡터 연산을 레인의 타입과 수 (128, 256, 512비트 포함) 마다 하나씩 쓴 함수를 경계값으로 부르고, 결과의 해시가 해석기의 것과 다른 함수의 이름을 출력한다. 모두 맞으면 `y` 만 출력한다.

## 프로그램의 MIR

- **패치 둘.** `judge/mir/official.patch` 는 함수 몇 개로 된 프로그램을 만드는 테스트를, `units.patch` 는 여러 crate 로 된 프로그램을 만드는 테스트를 바꾼다. 무엇을 왜 바꿨는지는 패치의 앞에 있다. MIR 은 공식 최적화를 지나기 전의 것이다. 우리 경로에는 그 최적화가 없다. 그래서 공식 테스트가 한 프로그램을 여러 방법으로 만든 실행 파일들은 여기서 프로그램 하나이고, 한 번만 컴파일한다.
- **`programs.json` 에 실행 파일마다 MIR 의 해시가 있다.** 테스트가 쓰는 MIR 은 공식 소스와 패치만으로 정해진다. 그래서 `~/.cache/vega/vectors/` 에 해시를 이름으로 두고, 번역기를 고쳐도 테스트를 다시 빌드하지 않는다. 이 컴퓨터에 없는 것이 있으면 스스로 테스트를 모두 빌드해 쓰고, 해시가 다르면 실패한다. 패치의 내용 (앞의 설명은 아니다) 이나 `alignment.rs` 를 고치면 단위 테스트가 `--pin` 을 돌리라고 알린다.
- 테스트 40개는 실행 파일 하나로 빌드한다. 코드의 대부분이 같아서 따로 빌드하는 것보다 훨씬 빠르다. 어느 테스트를 돌릴지는 실행 파일의 이름 (심볼릭 링크) 이 정한다.

## 판정하지 않는 것

`not-applicable.json` 에는 두 종류만 넣을 수 있다: x86 명령의 바이트를 읽는 테스트 (`x86-code`), 오브젝트나 링커를 테스트해서 프로그램의 MIR 이 없는 것 (`no-program`). 이유를 함께 적는다. 목록에 있는데 테스트가 MIR 을 쓰면 `--count` 와 `--programs` 가 실패한다. 지금은 비어 있다: 414개 모두 MIR 이 있다.

**열린 결함.** 아직 고치지 않은 결함을 보이는 실행 파일은 `open-defects.json` 에 결함 기록 (`judge/ledger/`) 의 번호, 실패하는 방법과 함께 적는다. `--programs all` 은 그 방법에서만 건너뛰고, 건너뛴 것을 출력하고 결과에 센다. 기록이 닫히면 이 목록이 오류가 되므로 다시 판정하게 된다. 테스트 하나를 이름으로 돌리면 건너뛰지 않는다.

| 결함 | 실행 파일 | 이유 |
|---|---|---|
| 6 | `scopes-returns-*` 7개 | `with_witness` 를 겹쳐 쓴 프로그램. 번역기가 본문을 타입마다 복사해서 복사본의 수가 곱해지고, 번역기의 메모리 한도 1 GB 를 넘는다 |
| 11 | `cold` 1개 | 제네릭 함수 45단계가 저마다 두 타입으로 다음 단계를 부른다. 복사본이 2^45개 필요하다. rustc 처럼 타입마다 복사하는 컴파일러는 만들 수 없는 프로그램이다 |
| 21 | `code-half`, `mir-half` 2개, `O3` 만 | Apple clang 21 의 링커가 명령을 고르다 죽는다 (`judge/llvm-known/mul-of-sum-with-zero-vector.ll`). 틀린 코드가 나오는 것은 아니다. `O1` 과 LLVM 23.1.1 에서는 맞다 |

**꼬리 호출.** `leaving` 은 반환 직전의 호출을 1천만 번 겹쳐 부른다. 그런 호출이 부른 쪽의 프레임을 대신해야만 스택에 들어간다. 공식 의미는 이것을 허용하지만 약속하지 않고, 개발 빌드 (`O1`) 는 크래시 보고서를 위해 일부러 프레임을 남긴다. 그래서 `O3` 와 `llvm-O3` 에서만 판정한다.

## 결과의 수

`executables` 는 판정한 실행 파일, `programs` 는 그 가운데 서로 다른 프로그램, `builds` 는 실제로 컴파일해 돌린 (프로그램, 방법) 의 수다. 요청한 방법에서 돌지 않은 프로그램은 빌드 오류가 아니어도 실패로 적는다. `functions` 는 프로그램의 MIR 에 있는 함수의 합이고, `open defects` 는 위의 목록에 있는 실행 파일이다.

2026-12-24 의 결과: `executables` 406, `programs` 279, `builds` 835, `functions` 643,833, `wrong` 0. 414개에서 어느 방법으로도 판정하지 못한 8개가 빠진 수다.

## 시간

`--programs all --planted` 가 M5 Pro 15코어에서 3분 18초, 다른 작업과 나눠 쓸 때 (부하 80 에서 110) 20분 걸렸다. CPU 는 15분, 메모리는 1.0 GB 다. 공식 테스트를 빌드해 프로그램을 쓰는 일 (`--write`, 이 컴퓨터에 프로그램이 없을 때의 첫 실행) 은 여기에 약 15분을 더한다. 프로그램은 231 MB 다.

## 정렬

공식 프로그램은 벡터의 주소를 거의 보지 않고, ARM64 의 로드는 대개 정렬이 틀려도 된다. 그래서 `alignment.rs` 가 벡터 (16바이트부터 512바이트까지) 의 주소가 크기로 나누어떨어지는지를 스택, 정적 변수, 스레드 로컬, 힙, 인자와 결과, 구조체 안에서 확인한다.

## 차이가 나오면

`problem: codegen/quick/tests/runs/mir-returns-0 as O1 is wrong: with 00 in its stack, from line 1 on it printed ...` 처럼 나온다. `refused` 는 번역기가, `uncompiled` 는 clang 이나 링커가 받지 않은 것이다. 벡터 프로그램은 틀린 함수의 이름을 출력하고, 이름에 연산과 타입과 레인 수가 있다. 한 방법에서만 틀리면 LLVM 의 단계다 (`judge/mir/lib/passes.ts`). `node judge/ledger.ts new --found-by vectors --seed <실행 파일>` 로 적고, 고치면 `translate/tests/` 에 테스트를 넣고 닫는다. LLVM 의 결함이면 가장 작은 IR 을 `judge/llvm-known/` 에 둔다.
