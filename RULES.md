# 이 저장소의 규칙

이 저장소는 맥에서 직접 도는 Rattle 컴파일러를 만든다. 공식 소스는 그대로 쓰고, 여기서는 그 뒤쪽을 만든다: MIR (타입과 소유권 검사가 끝난 중간 형식) 을 LLVM IR 로 바꾸는 번역기, 모든 프로그램에 들어가는 C 코드, 빌드 명령 `vrc`, 판정 도구. 소개와 설치 방법은 `README.md` 에 있다.

이 저장소는 혼자 완결된다. 이 컴파일러를 쓰는 프로젝트의 코드, 이름, 경로, 측정값은 코드와 문서와 커밋 메시지 어디에도 넣지 않는다. 그런 프로젝트는 이 저장소의 커밋이나 릴리스를 자기 쪽에서 고정해 쓴다. 다른 프로젝트에서 찾은 결함은 그 코드를 옮기지 않고, 새로 쓴 가장 작은 프로그램으로 재현한다.

## 규칙 여덟

1. 기댓값은 판정받는 생성기에서 얻지 않는다.
2. 지원하지 않는 것은 함수 이름이 있는 빌드 오류다. 실행 중 중단이나 기본값으로 두지 않는다.
3. 차이는 원인 없이 받아들이지 않는다.
4. 공식 소스는 고치지 않는다. 바꾸는 것은 이유가 있는 패치 파일이다 (`patches/`).
5. IR 에 `nsw`, `nuw`, `inbounds`, fast-math, TBAA, `mustprogress` 를 쓰지 않는다. 참조의 `noalias`, `readonly`, `dereferenceable`, `align` 은 아래 "참조의 보장" 의 조건에서만 쓴다 (2026-12-24 결정). LLVM 에 그 밖의 새 정보를 줄 때는 허용하는 공식 `logic/semantics` 의 줄을 적는다.
6. 고정된 clang 만 쓴다. `-O0` 은 쓰지 않고, 언제나 `-ffp-contract=off` 를 준다.
7. 최대 메모리가 5 GB 를 넘는 큰 작업은 컴퓨터 전체에서 한 번에 하나만 돌린다. 컴파일러 자신을 컴파일할 때 clang 은 최대 6개다.
8. 코드 안의 글자 (주석, 오류, 테스트 이름, 설정 값) 는 모두 영어다. 문서와 커밋 메시지는 한국어다.

## 참조의 보장

`&mut T` 가 가리키는 메모리는 그 참조로만 쓴다. 소유권 검사기가 이것을 확인하지만 MIR 에는 남지 않고, 공식 의미에도 별칭 모델 (포인터 둘이 같은 메모리를 가리켜도 되는지의 규칙) 이 없다 (`logic/semantics/README.md:68`). 그래서 `unsafe` 코드가 겹치는 `&mut` 둘을 만들어도 공식 의미에서는 정의된 동작이다. 그런 함수에 `noalias` 를 붙이면 오류 없이 결과가 틀린다. 2026-12-24 에 아래 조건으로 LLVM 에 알리기로 정했다.

**알리는 조건.** 모두 맞을 때만 알린다. 하나라도 모르면 알리지 않는다. 그러면 느릴 뿐 결과는 맞다.

- 함수가 `unsafe` 가 없는 crate 의 것이다. 매크로의 정의와 매크로가 펼친 코드도 센다. `thread_local!` 이 펼친 코드에는 `unsafe` 가 있으므로, 이것을 쓰는 crate 는 `unsafe` 가 있는 crate 다. 컴파일러가 프로그램마다 더하는 기본 할당기만 세지 않는다. 표준 라이브러리의 crate 에는 모두 `unsafe` 가 있다.
- 매개변수의 타입이 소스에서 `&mut T` 나 `&T` 다. 슬라이스와 `&str` 도 든다.
- `T` 의 바이트를 다른 포인터로 쓰는 일이 없다. `UnsafeCell` 이나 `PhantomPinned` 가 안에 있는 타입, 코루틴 프레임, `Waker` 는 뺀다. 포인터 너머는 보지 않는다.

**`unsafe` 코드가 지킬 규칙.** `unsafe` 코드 (C 코드도 같다) 가 다른 함수에 참조를 넘기면, 그 함수가 도는 동안 다음을 지킨다. 어기면 정의되지 않은 동작이다.

- `&mut T` 가 가리키는 메모리를 그 참조에서 나오지 않은 포인터로 읽거나 쓰지 않는다.
- `&T` 가 가리키는 메모리에 아무도 쓰지 않는다. `UnsafeCell` 안은 예외다.
- 두 참조가 가리키는 메모리는 `T` 의 크기만큼 할당되어 있고, 주소는 `T` 의 정렬에 맞는다. 함수가 돌아올 때까지 해제하지 않는다.
- 다른 포인터로 바꿀 수 있는 값을 다른 타입의 바이트로 숨기지 않는다. 숨겨야 하면 `UnsafeCell` 에 넣는다. 자기 안을 가리키는 값에는 `PhantomPinned` 를 넣는다.

표준 라이브러리가 이 규칙을 지키는지 확인한 목록은 `translate/REFERENCES.md` 에 있다. 공식 소스의 버전을 바꾸면 이 목록을 다시 확인한다.

**`unsafe` 없이 어기는 경우.** 증명하지 않은 빌드에서는 안전한 함수의 `requires` 를 아무도 확인하지 않는다. 공식 문서도 이런 빌드에서는 안전한 코드가 메모리를 망가뜨릴 수 있다고 적었다 (`docs/THREAT_MODEL_DETAILS.md` 의 "Safe code can corrupt memory in an unproved build"). `requires` 를 어긴 호출이 겹치는 참조나 범위 밖의 참조를 만들면 이 규칙을 어긴 것이고, 결과를 보장하지 않는다.

## 변경을 올리는 방법

1. `origin/dev` 에서 브랜치를 만든다. 변경마다 작업 트리를 따로 쓰면 도구 폴더가 섞이지 않는다: `git worktree add -b <이름> .claude/worktrees/<이름> origin/dev`.
2. 커밋한다. 제목은 `feat`, `fix`, `test`, `refactor`, `docs`, `chore` 가운데 하나로 시작하고, 본문에 이유를 적는다.
3. `git fetch origin && git rebase origin/dev`
4. `node judge/run.ts quick`. Rattle 이 맞게 도는지 적은 비용으로 확인한다. 무거운 `change` 는 main 에 합칠 때 돌린다. 고친 것을 확인하는 항목이 `change` 에만 있으면 그 항목만 골라 돌린다. 새 검사는 `judge/<이름>/item.json` 으로 등록한다 (`judge/README.md`).
5. `git push origin HEAD:dev`. 거절되면 3부터 다시 한다. merge 커밋과 강제 push 는 하지 않는다.
6. 작업 트리와 브랜치를 지운다.

`main` 에는 `node judge/run.ts change` 를 통과한 커밋만 올린다. `node chain/release.ts` 가 그 커밋의 릴리스를 올리고 `main` 을 옮긴다. 릴리스는 지우거나 고치지 않으므로 올리기 전에 `--dry-run` 의 결과를 사람이 확인한다. 밖에서 보내는 변경은 `dev` 로 pull request 를 연다.

## 고정한 것

| 명령 | 하는 일 |
|---|---|
| `node chain/fetch.ts` | 공식 소스와 AnTT 의 crate 를 받고 모든 파일을 확인한다. 이미 있으면 확인만 한다. 공개 저장소에서 받지 못하면 우리 사본에서 받는다 |
| `node chain/mirror.ts` | 받은 것의 사본을 이 저장소의 릴리스 `source-9493ee9075` 에 올린다. 이미 있으면 아무것도 바꾸지 않는다 |
| `node chain/pack.ts` | 참조 팩 (공식 소스를 x86-64 컴퓨터에서 빌드한 결과) 을 받고 모든 파일을 확인한다. 이미 있으면 확인만 한다. 팩은 저장소 `VegaLabsHQ/rattle-bootstrap` 이 `chain/hosted/` 의 작업으로 만든다 |
| `node chain/patched.ts` | 공식 소스에 `patches/` 의 패치를 적용한 컴파일러를 만들어 도구 폴더 `build/toolchain/` 에 둔다. 프로그램을 만드는 명령은 모두 이 폴더를 쓰고, 패치가 바뀌었으면 다시 만들라고 알린다. 약 4분 걸린다 |
| `node chain/native.ts compiler` | 패치하지 않은 공식 컴파일러를 `build/native/compiler/rattle` 로 만든다. 증명 검사기 AnTT 의 라이브러리가 저장소에 없으면 먼저 빌드한다 (메모리 약 10 GB). 단계마다의 시간과 메모리는 `chain/README.md` 에 있다 |
| `node chain/native.ts first-programs` | 도구 폴더의 컴파일러로 공식 첫 프로그램 26개를 컴파일해 참조 팩, 기대 출력과 비교한다. 번역기, 런타임, 링크를 고치면 돌린다 |
| `node chain/reproduce.ts [--jobs <개수>]` | 바이트 테스트. 지금 작업 트리의 공식 컴파일러를 새로 만들고, 그것으로 컴파일러 자신의 소스를 컴파일해 파일 1,465개를 참조 팩과 바이트까지 비교한다. 번역기, 런타임, clang 이 바뀌면 돌린다. 패치한 컴파일러는 `--compiler <파일> --other-compiler-line` 으로 비교한다. 자세한 것은 `chain/README.md` 에 있다 |
| `build/toolchain/bin/vrc check\|build\|run\|clean` | 프로그램을 검사하고, 빌드하고, 실행한다. 컴파일한 결과는 모든 작업 트리가 함께 쓰는 저장소에 둔다. 옵션과 규칙은 `vrc/README.md` 에 있다 |
| `node judge/lib/build.ts --manifest <vrc.json> --level O1\|O3 --out <파일>` | 판정 도구가 프로그램을 만드는 명령이다. TypeScript 에서는 같은 파일의 `buildProgram` 을 부른다. 지금 작업 트리의 `vrc` 를 빌드해 도구 폴더에 넣고 `vrc build` 를 부른다. 판정 도구는 다른 방법으로 프로그램을 만들지 않는다 |
| `node judge/sample/measure.ts` | 200,000줄 프로그램에서 한 줄을 고치고 연결할 때까지의 시간을 잰다. 다른 작업이 함께 돌면 길어진다 |
| `node chain/release.ts --dry-run` | 지금 커밋의 릴리스를 `build/release/` 에 만들고 올리지는 않는다. 옵션 없이 돌리면 릴리스 `r<번호>` 로 올리고 `main` 을 옮긴다. 내용과 순서는 `chain/README.md` 의 "릴리스" 에 있다 |
| `node chain/origins.ts --check` | 가져온 파일의 표 (`ORIGINS.md`) 를 첫 커밋과 비교하고, 패치가 바꾼 공식 파일마다 이유가 있는지 본다 |
| `node pins/apple.ts` | Apple 의 clang, 링커, SDK 의 사본을 만들고 모든 파일을 확인한다 |
| `node pins/ios.ts` | iOS 와 iOS 시뮬레이터의 SDK 를 같은 방법으로. iOS 용으로 빌드할 때와 판정 항목 `units`, `ios` 에 필요하다 |
| `node runtime/test.ts` | 런타임의 테스트를 릴리스 빌드, AddressSanitizer, ThreadSanitizer 로 한 번씩 돌린다. 이름을 주면 그 테스트만 돌린다 |

- 고정 값은 `pins/pins.json` 하나에 있다. 값이 다르다는 오류가 나면 값을 고치지 않고 왜 달라졌는지부터 찾는다.
- "Apple clang" 은 언제나 `~/.vega/toolchains/` 의 사본이다 (`pins/apple.ts` 의 `appleTools()`). Apple 의 파일은 저장소와 릴리스에 넣지 않는다.
- 공식 소스는 `~/.cache/vega/rattle-official-9493ee9075ea/` 에 읽기 전용으로 있다. AI 에게 쓴 지시 파일 (`AGENTS.md`, `CLAUDE.md`, 루트의 `skills/`) 은 뺐다.
- 참조 팩은 `~/.cache/vega/rattle-ref-<팩 SHA-256 앞 12자>/` 에 읽기 전용으로 있다 (`chain/pack.ts` 의 `packFolder()`).
- `chain/hosted/` 가 원본이고 저장소 `VegaLabsHQ/rattle-bootstrap` 의 파일은 그 사본이다.
- 공식 `antt/` 를 cargo 로 다룰 때는 고정한 nightly 의 `cargo` 를 전체 경로로 부르고 `chain/fetch.ts` 의 `anttCargoArgs()` 를 더한다.

## 폴더

| 폴더 | 내용 |
|---|---|
| `translate/` | MIR 을 LLVM IR 로 바꾸는 번역기. 외부 crate 를 쓰지 않는다 |
| `vrc/` | 검사, 빌드, 실행, 테스트, 증명 명령 |
| `runtime/` | 모든 프로그램에 들어가는 C 코드 |
| `antt-link/` | 증명 검사기 AnTT 를 컴파일러에 연결하는 라이브러리 |
| `patches/` | 공식 소스의 패치와 그 테스트 프로그램 (`tests/`) |
| `chain/` | 소스를 받고 컴파일러와 릴리스를 만드는 스크립트 |
| `judge/` | 판정 도구: 검사 명령 (`run.ts`), 항목, 결함 기록 (`ledger.ts`) |
| `probes/`, `platform/` | 시스템 기능을 확인하는 프로그램, 다른 플랫폼 |
| `pins/` | 고정 값과 Apple 도구의 사본 |
| `build/` | 만들어지는 파일. 커밋하지 않는다 |
