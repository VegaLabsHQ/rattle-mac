# judge

컴파일러가 맞는지 판정하는 도구다. dev 에 push 하기 전에는 `quick`, main 에 합치기 전에는 `change` 를 돌린다.

```
node judge/run.ts quick       # 5분 아래. 편집하는 동안, 그리고 push 앞에서
node judge/run.ts change      # 25분 아래. main 에 합치기 전에
node judge/run.ts adoption    # 사람이 시작한다. 밤마다 저절로 도는 작업으로 만들지 않는다
```

항목마다 결과, 시간, CPU 시간, 센 수를 한 줄씩 출력하고, 같은 내용을 `judge/results/<커밋>.json` 에 쓴다 (커밋하지 않는다). 하나라도 `fail` 이면 종료 코드가 1 이다. 실패한 항목은 출력의 끝부분을 보여 주고, 전체는 `build/judge/<단계>-<항목>.{out,err}` 에 있다.

- 시간이 한도를 넘는 항목은 자식 프로세스까지 끝내고 `fail` 로 적는다. 판정 도구가 `kill -9` 로 끝나도 항목은 함께 끝난다.
- 지난 실행의 시간이 짧은 항목부터 돈다.
- 통과한 결과는 입력의 해시로 저장한다. 입력과 도구 버전이 그대로면 다시 돌지 않고 `pass (stored)` 로 적는다. 저장한 곳은 git 공용 폴더의 `vega-judge/` 이고 모든 작업 트리가 함께 쓴다.
- 컴파일러를 쓸 수 있는 항목 (입력에 `chain/` 이 있는 항목) 을 돌리기 전에, 도구 폴더의 컴파일러가 지금 소스의 것이 아니면 먼저 다시 빌드한다. 통과한 결과를 소스의 해시로 저장하므로, 다른 소스로 만든 컴파일러의 결과가 섞이면 안 된다.
- 단계의 시간이 한도를 넘으면 가장 오래 걸린 항목을 알린다. 그때 항목의 수를 줄이지 않는다.
- 커밋된 코드에서 `change` 나 `adoption` 의 모든 항목이 통과하면 (돌지 않은 항목이 있으면 아니다) 커밋과 실행 파일의 해시를 `build/toolchain/judged.json` 에 적는다. `vrc prove` 가 이 번호를 출력한다. 도구 폴더의 컴파일러를 다른 소스로 만들었으면 (`built-from.txt`) 적지 않는다.

## 항목

| 항목 | 확인하는 것 |
|---|---|
| `units` | 이 저장소의 테스트: `cargo test`, 모든 `*.test.ts`, `runtime/test.ts` (`quick` 은 새니타이저 빌드 둘을 뺀다) |
| `format` | `cargo fmt --check`, `cargo clippy -D warnings` |
| `english` | 문서 (`.md`) 가 아닌 파일의 이름과 내용에 한글이 없다 |
| `byte-test` | 맥의 컴파일러가 공식 컴파일러의 파일 1,465개를 바이트까지 똑같이 쓴다 (`chain/README.md`). `quick` 에는 없다 |
| `patched` | 패치한 컴파일러를 두 번 이어서 만들면 결과가 같고, 패치는 닿을 수 없는 crate 197개와 공식 소스를 컴파일한 결과를 바꾸지 않으며, 하려던 일을 한다 (`chain/README.md`). 끝나면 그 컴파일러가 도구 폴더에 있다. `quick` 에는 없고, 그때 `units` 는 도구 폴더가 없으면 패치의 동작 테스트를 건너뛴 수로 센다 |
| `csig` | Rattle 이 C 함수를, C 가 Rattle 함수를 부를 때 값이 clang 과 같은 위치로 간다: 무작위 서명 (두 방향), `objc_msgSend` 서명 84개, 공식 `tests/ffi` 의 셋 (`judge/csig/README.md`). 이 작업 트리의 도구 폴더가 있어야 한다 |
| `enter` | C 가 Rattle 함수를 부르는 프로그램: 공식 `tests/ffi` 의 넷, C 가 만든 스레드 1,000개의 스레드 로컬과 힙, 그 스레드의 스택 오버플로 40가지, ThreadSanitizer, `main` 이 없는 라이브러리 (`judge/enter/README.md`). 이 작업 트리의 도구 폴더가 있어야 한다 |
| `crash` | 실패한 프로그램의 크래시 보고서에 함수의 이름이 순서대로 있고, 검사 50개를 `atos` 가 맞는 파일과 줄로 찾는다 (`probes/crash/README.md`). `quick` 에는 없고, Time Profiler 는 `adoption` 에만 있다 |
| `mac` | 창과 Metal 을 쓰는 프로그램 하나의 값이 rustc 빌드와 같고, 세 가지 실패의 크래시 보고서에 이름이 모두 있고, 실행 파일에 M1 에 없는 명령, x18, 공개되지 않은 이름이 없다 (`probes/mac/README.md`). `quick` 에는 없다 |
| `mac-window` | 그 프로그램의 창을 30분 동안 띄워 프레임 간격, 메모리, 소리, 검사 도구의 메시지를 본다. 화면이 켜져 있어야 한다. 시간을 재므로 `quiet` 다 |
| `vrc` | `vrc` 를 진짜 컴파일러로 확인한다: 공식 단위 테스트 77개 (`judge/suite/unit.ts`), 공식 테스트 러너의 보고서와 같은 판정, AppKit, Metal, C, C++ 를 부르는 프로그램 (`probes/link`), 일부러 넣은 잘못된 쓰기와 데이터 경쟁 (`probes/sanitize`), 패닉으로 끝나는 테스트가 크래시 보고서를 남기지 않는 것, 두 폴더의 동시 빌드 10번. 이 작업 트리의 도구 폴더가 있어야 하고 `quick` 에는 없다 |
| `proof` | 표준 라이브러리와 공식 프로그램 `cat` 이 MIR 까지 증명되고, 거짓 계약과 바뀐 MIR 파일이 거부되며, C 함수를 부르는 프로그램은 사람이 받아들인 계약의 목록으로만 판정을 받고, 2,000줄 crate 가 한 줄 수정 뒤 30초 안에 다시 증명된다 (`vrc/PROVE.md`). `vrc prove` 가 잠금을 스스로 잡으므로 `heavy` 가 아니다. `quick` 에는 없다 |
| `suite` | 공식 테스트를 Bazel 없이 돌린다: 프로그램 1,087개를 `-O1` 과 `-O3` 로, 그 MIR 을 공식 해석기로, 오류 문구 444개, 공식 crate 의 단위 테스트 77개. 맥에서 통과할 수 없는 테스트는 종류와 이유가 적힌 예외 목록에 있고, 대신하는 프로그램이 같은 성질을 확인한다. 이미 아는 실패는 결함 기록에 열려 있어야 하고, 틀리게 바꾼 기대값을 이 판정 도구가 알아채는지도 본다 (`judge/suite/README.md`). `change` 는 8분의 1만, `adoption` 은 모두 돌린다. `quick` 에는 없다. 이 작업 트리의 도구 폴더가 있어야 한다 |
| `proof-antt` | 증명 검사기 AnTT 자신의 테스트 전체가 이 맥에서 통과한다. macOS 에 없는 기능을 쓰는 테스트는 목록에 이유와 함께 있다 (`vrc/PROVE.md` 의 "AnTT 자신의 테스트"). `adoption` 에만 있고, 빌드가 `heavy.lock` 을 스스로 잡으므로 `heavy` 가 아니다 |
| `mir` | 공식 생성기의 무작위 MIR 프로그램이 `-O1` 과 `-O3` 에서 공식 해석기와 같은 값을 출력한다. `change` 는 LLVM 23.1.1 로도 컴파일한다 (`judge/mir/README.md`) |
| `ops` | 스칼라 연산 전부가 모든 방식과 타입에서 경계값, 8비트의 모든 쌍, 무작위 값에 맞는 결과를 낸다. 기댓값은 셋이다: 공식 해석기, C 로 따로 쓴 프로그램, x86-64 컴퓨터의 공식 컴파일러. `adoption` 은 `f32` 2^32 개도 전부 넣는다 (`judge/ops/README.md`) |
| `mir-adoption` | 같은 것을 시드 1,000,000개로. `background` 다 |
| `vectors` | 공식 코드 생성기 테스트의 실행 파일 414개 (함수 81,726개가 스스로 확인하는 벡터 프로그램 26개 포함) 가 ARM64 에서 공식 기댓값과 같다: `-O1`, `-O3`, LLVM 23.1.1 (`judge/vectors/README.md`). `quick` 은 공식 트리에서 센 수와 목록만 비교한다 |
| `source` | 공식 생성기의 무작위 소스 프로그램이 rustc 와 우리 컴파일러에서 같은 일을 하거나, 그 차이가 `judge/source/differences.json` 에 있다 (`judge/source/README.md`). 공식 해석기와 우리 결과가 다르면 언제나 실패다. `quick` 에는 없고, `adoption` 은 공식 방언 프로그램 602개를 비교한다. 이 작업 트리의 도구 폴더가 있어야 한다 |
| `source-adoption` | 무작위 소스 프로그램 5,000개. `background` 다 |
| `sample` | 200,000줄 프로그램의 첫 빌드와 한 줄 수정이 한도 안에 끝난다 (`vrc/README.md` 의 표). 시간을 재므로 `quiet` 다 |
| `threads` | 메모리 순서 프로그램 944개가 공식 의미가 허용하는 결과만 내고, 일부러 틀리게 만든 대조군은 금지된 결과를 낸다. 원자적 연산의 명령, 스택 오버플로 80가지, 스레드 시작과 끝, 1분의 섞은 실행, 스레드 수와 관계없이 같은 비트 (`judge/threads/README.md`). `quick` 에는 없다. 이 작업 트리의 도구 폴더가 있어야 한다 |
| `threads-long` | 섞은 실행 24시간과, 나눠서 계산하는 시간이 rustc 의 1.25배 이하인지. `quiet` 다 |
| `kernels` | 커널 13개의 결과가 rustc 와 비트까지 같다: Apple clang 의 `-O3` 와 `-O1`, LLVM 23.1.1 의 `-O3` (`judge/kernels/README.md`). `quick` 에는 없다. 시간은 판정하지 않는다 |
| `ir-spelling` | 우리 IR 을 다른 도구 체인도 읽는다: 판정 도구의 프로그램 `hello` 와 `kernels`, 200,000줄 프로그램 (`quick` 에는 없다), 공식 생성기의 무작위 프로그램을 Apple clang 과 LLVM 23.1.1 이 경고 없이 컴파일하고, Android, Windows, Linux, PlayStation 5 의 오브젝트가 만들어지고, 한쪽만 읽는 표기의 실수가 없다. 이 작업 트리의 도구 폴더가 있어야 한다 |
| `ios` | iOS 용 라이브러리가 공개된 함수만 부르고 Swift 앱에 연결된다. 실행은 macOS 의 앱으로만 한다. 시뮬레이터에서 실행하는 명령은 `platform/README.md` 에 있다. `quick` 에는 없다 |
| `rules` | IR 에 금지된 정보가 없다 (`translate/tests/emitted.rs` 의 `forbidden_facts`), 가져온 파일의 blob id 가 `ORIGINS.md` 와 같다, 결함 기록이 규칙에 맞다 |
| `llvm-known` | LLVM 이 조용히 틀린 코드를 만드는 것으로 알려진 프로그램 77개를 Apple clang 과 LLVM 23.1.1 의 `-O1`, `-O2`, `-O3` 로 돌린다. Apple clang 이 틀리는 것마다 우리 IR 에 생길 수 없는 이유, 번역기가 피한다는 테스트, 열린 결함 가운데 하나가 있어야 한다 (`judge/llvm-known/README.md`). `quick` 에는 없다 |
| `ub` | 무작위 MIR 프로그램 2,000개의 IR 을 LLVM 의 해석기 `llubi` 가 정의되지 않은 동작 없이 끝까지 실행하고, 출력이 공식 해석기와 같다 (`judge/ub/README.md`). `quick` 에는 없다 |
| `faults` | 번역기와 런타임에 일부러 심은 한 줄짜리 오류 300개 가운데 285개 이상을 위의 항목들이 찾는다 (`judge/faults/README.md`). `adoption` 은 며칠 걸리는 실행의 결과만 읽는다 |

### 항목 더하기

새 `*.test.ts` 와 Rust 테스트는 `units` 가 스스로 찾는다. 그 밖의 검사는 `judge/<이름>/item.json` 하나로 등록한다. 다른 파일은 고치지 않는다.

```json
{"id": "csig", "command": ["node", "judge/csig/run.ts"],
 "tiers": {"quick": ["--count", "200"], "change": ["--count", "2000"], "adoption": ["--count", "100000"]},
 "seconds": 600, "heavy": false, "inputs": ["translate/", "runtime/", "judge/csig/"]}
```

| 필드 | 뜻 |
|---|---|
| `id` | 폴더의 이름 |
| `command` | 저장소의 루트에서 실행할 명령 |
| `tiers` | 단계마다 명령 뒤에 붙는 인자. 없는 단계에서는 돌지 않는다 |
| `seconds` | 시간 한도. 앞에서 순서나 잠금을 기다린 시간은 세지 않는다. 명령이 스스로 잡는 잠금 (`vrc prove`) 을 기다린 시간은 센다 |
| `inputs` | 결과가 달라질 수 있는 파일과 폴더 (폴더는 `/` 로 끝난다. `./` 는 모두). 항목의 폴더, `judge/lib/`, `chain/lib/`, `pins/pins.json`, `rust-toolchain.toml` 은 적지 않아도 들어간다. 빠뜨린 입력이 바뀌면 옛 결과를 쓰게 되므로 읽는 것을 모두 적는다 |
| `gigabytes` | 시작하기 전에 있어야 하는 메모리. 적지 않으면 4 다 |
| `heavy`, `background`, `quiet` | 컴퓨터를 나눠 쓰는 방법. 아래에 있다 |

명령의 마지막 출력 줄이 결과다.

```json
{"result": "pass", "counts": {"cases": 200}}
{"result": "fail", "reason": "2 of 200 differ", "counts": {"cases": 200}}
{"result": "not-run", "reason": "no display"}
```

`pass` 에는 0 보다 큰 수가, 나머지에는 이유가 있어야 한다. 없으면 실패다. 종료 코드가 0 이 아닌데 `pass` 라고 하거나 결과가 없어도 실패다. 여러 부분을 차례로 도는 항목은 `judge/lib/steps.ts` 의 `runSteps` 를 쓴다.

## 컴퓨터를 나눠 쓰기

메모리가 24 GB 인 컴퓨터를 다른 작업과 나눠 쓰는 것을 기준으로 정했다. 규칙은 `judge/lib/machine.ts` 와 `chain/lib/heavy.ts` 가 지킨다.

- **`heavy`: 최대 메모리가 5 GB 를 넘는 것.** `gigabytes` 를 꼭 적는다. 컴퓨터 전체에서 하나만 돈다. `~/.cache/vega/heavy.lock` 을 잡고, 메모리가 그만큼 있을 때까지 기다린 뒤 (무엇이 메모리를 쓰는지 출력한다) 띄운다. `~/.vega/heavy-wrapper.json` 에 큰 프로그램 앞에 붙일 명령을 단어의 목록으로 적어 두면 (`["/경로/프로그램", "인자"]`) 그 명령으로 띄운다. 이 컴퓨터의 다른 큰 작업을 기다리게 할 때 쓴다. 파일이 없으면 바로 띄운다. 항목의 명령이 이 잠금을 스스로 잡으면 (`chain/antt.ts`, `vrc prove`) 끝없이 기다리게 되므로 `heavy` 로 적지 않는다.
- **`background`: CPU 10시간을 넘는 것.** 항목의 프로그램이 `runBatches` 로 일을 배치로 나눠 돈다. `taskpolicy -c utility` 로, 컴퓨터 전체에서 한 번에 한 실행, 프로세스 최대 10개, 메모리의 합 최대 6 GB 다. 배치의 프로그램이 `bytes` 보다 많이 쓰면 macOS 가 끝낸다 (그 프로그램이 띄운 자식의 메모리는 세지 않으므로 `bytes` 에는 자식의 것까지 넣는다). `heavy.lock` 이 잡힌 동안에는 도는 배치만 끝내고 새 배치를 시작하지 않는다. 다른 프로젝트의 잠금도 기다리게 하려면 `~/.vega/pause-locks.json` 에 잠금의 절대 경로를 목록으로 적는다 (`["/경로/잠금"]`). 잠금은 대상이 `PID|시작 시각|이름` 인 심볼릭 링크이고, 시작 시각은 `ps -o lstart` 의 형식이다. 파일이 없으면 기다리는 잠금도 없다. 끝난 배치를 `record` 파일에 적으므로 같은 명령을 다시 부르면 거기서 이어서 돈다. `key` 가 바뀌면 처음부터 돈다. 시간 한도는 배치마다 있어서 `item.json` 에 `seconds` 를 적지 않는다.
  터미널을 닫은 뒤에도 돌아야 하면 `judge/lib/background.ts` 로 시작한다. 커밋의 사본을 `~/.cache/vega/<종류>/<커밋>/` 에 만들고 거기서 돌므로 작업 트리를 고치거나 지워도 된다 (`judge/mir/run.ts --background`).
- **`quiet`: 시간을 재는 것과 24시간 실행.** `adoption` 에서도 `not-run` 으로 적기만 한다. 컴퓨터가 쉬는 시간에 사람이 `node judge/run.ts adoption --part quiet` 로 시작한다.

`background` 와 `quiet` 항목은 `adoption` 단계에만 있을 수 있다.

`heavy.lock` 은 심볼릭 링크이고 대상은 `PID|시작 시각|이름` 이다. 시작 시각은 주인 프로세스가 시작한 때 (1970년부터 센 초) 다. 주인이 죽었으면 다음이 가져간다. 여럿이 함께 가져가려다 새 주인의 잠금을 지우지 않도록, 지우는 일은 `heavy.lock.clearing` 파일의 `flock` 안에서 한다. 이 잠금을 잡는 다른 프로그램도 같은 방법을 쓴다.

## Apple clang 의 사본 바꾸기

모든 빌드는 Xcode 가 아니라 `pins/apple.ts` 가 만든 clang, 링커, SDK 의 사본을 쓴다. 그래서 Xcode 를 업데이트해도 우리가 만드는 코드는 바뀌지 않고, 아무것도 다시 확인하지 않아도 된다. 사본을 새 Xcode 의 것으로 바꿀 때만 아래 순서를 따른다. clang 이 바뀌면 우리 코드를 고치지 않아도 모든 프로그램의 기계어가 바뀌므로, 사본을 바꾸는 커밋에는 다른 변경을 넣지 않는다.

1. 새 Xcode 를 고른 상태 (`xcode-select -p`) 에서 `pins/pins.json` 의 `tools` 에 있는 `clang`, `xcode`, `ld`, `sdk` 를 새 버전으로 고치고 `apple` 을 `null` 로 둔다. 번역기의 테스트가 쓰는 폴더 이름 (`translate/tests/support/mod.rs`) 도 고친다.
2. `node pins/apple.ts` 를 돌린다. 새 폴더에 사본을 만들고 `apple` 에 파일의 해시를 적는다. 옛 사본은 다른 폴더에 그대로 있으므로 되돌릴 때는 커밋만 되돌리면 된다.
3. 아래가 모두 통과해야 push 한다. 앞의 것이 실패하면 뒤의 것을 돌리지 않는다.

   | 순서 | 명령 | 이유 |
   |---|---|---|
   | 1 | `node chain/reproduce.ts --jobs 15` (`byte-test`) | 새 clang 으로 만든 컴파일러가 공식 컴파일러와 같은 파일을 쓴다. 이것이 틀리면 나머지 결과를 믿을 수 없다 |
   | 2 | `node judge/llvm-known/run.ts` | 알려진 결함의 상태가 달라졌는지 본다. 틀리던 것이 맞게 되어도 실패로 나온다. 고쳐진 것은 `index.json` 의 `wrong` 과 `reach` 를 지우고 열린 결함을 닫는다. 새로 틀리는 것은 번역기가 피하게 하거나 새 결함으로 연다 |
   | 3 | `node judge/ub/run.ts` | 이 항목은 LLVM 23.1.1 로만 돈다. `pins.json` 의 `llvm` 도 바꿀 때 필요하다 |
   | 4 | `node judge/run.ts change` | 나머지 항목 전부 |
   | 5 | `node judge/faults/run.ts --background` | 판정 도구가 새 clang 에서도 심은 오류를 찾는다. 며칠 걸리므로 push 한 커밋으로 돌리고, 릴리스 전에 `--read` 로 확인한다 |

4. 실패하면 기댓값이나 허용 오차를 새 결과에 맞추지 않는다. 새 clang 의 결함이면 가장 작은 프로그램을 `judge/llvm-known/` 에 더하고 결함 기록을 연 뒤, 옛 사본에 머무른다.
5. 속도는 여기서 판정하지 않는다. `node judge/kernels/run.ts --rounds 20` 의 시간을 옛 사본의 것과 비교해 커밋 메시지에 적는다.

## 결함 기록

결함마다 `judge/ledger/<번호>.json` 하나다.

```
node judge/ledger.ts new --component translate/src/body.rs --found-by mir --severity 1 --seed 12
node judge/ledger.ts close 1 --root-cause "A, so B, so C" --class sign-extension --test translate/tests/running.rs::keeps_the_sign --fix <커밋>
node judge/ledger.ts list
```

| 필드 | 뜻 |
|---|---|
| `seed`, `program` | 무작위 프로그램의 시드와 가장 작은 프로그램의 경로. 다시 볼 수 있어야 하므로 하나는 있어야 한다 |
| `rootCause`, `class` | 원인을 "A 때문에 B, B 때문에 C" 로 쓴 것과 그 분류 (소문자 단어를 `-` 로 잇는다) |
| `component` | 결함이 있던 파일 |
| `foundBy`, `fix` | 찾은 판정 항목, 고친 커밋 |
| `test` | 고치지 않으면 실패하는 테스트. `<파일>::<이름>` 이고 파일이 있어야 한다 |
| `severity` | 1 은 조용히 틀린 결과나 메모리 손상, 2 는 멈춘 빌드나 프로그램, 3 은 나머지 |
| `state` | `open`, `closed` |

`rootCause`, `class`, `test` 가 없으면 닫히지 않는다. 같은 파일에서 같은 `class` 의 심각도 1 이 두 번이면 `list` 가 그 파일을 공식 의미에서 다시 써야 한다고 알린다. 두 브랜치가 같은 번호를 쓰면 rebase 가 충돌로 알리므로, 나중 것의 파일 이름을 다음 번호로 바꾼다.
