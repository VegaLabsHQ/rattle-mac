# 새니타이저 확인

증명 없이 빌드한 프로그램의 잘못을 `vrc run --sanitize` 가 함수 이름과 함께 찾는지 확인한다. `node judge/vrc/run.ts sanitize` 가 두 최적화 수준에서 돌린다.

| 폴더 | 내용 | 기대 |
|---|---|---|
| `write/` | 힙 블록의 끝을 넘어 쓴다 | `--sanitize address` 가 `write::write_at` 을 알린다 |
| `race/` | 두 스레드가 순서 없이 같은 수를 고친다 | `--sanitize thread` 가 두 스레드의 `race::add_one` 을 알린다 |
| `right/` | 힙을 모든 방법으로 쓰고 (늘리기, 줄이기, 0 으로 채우기, 큰 정렬), 스레드가 락과 원자적 연산과 채널로 나눠 쓴다 | 두 새니타이저 모두 조용하고, 출력이 보통 빌드와 같다 |
