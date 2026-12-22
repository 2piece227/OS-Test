# 진행 상황

| 단계 | 상태 | 증거 |
|---|---|---|
| 1. CPU 코어 | 통과 | [logs/stage1-riscv-tests.log](logs/stage1-riscv-tests.log), [logs/stage1-fpu.log](logs/stage1-fpu.log) |
| 2. MMU, 타이머, 인터럽트, UART | 통과 | [riscv-tests](logs/stage2-riscv-tests.log), [장치](logs/stage2-bare.log), [OpenSBI](logs/stage2-opensbi.log) |
| 3. 리눅스 부팅, 터미널 | 통과 | [Node 부팅 로그](logs/stage3-node-boot.log), [브라우저 시리얼 로그](logs/stage3-browser-serial.log), [스크린샷](logs/stage3-browser.png) |
| 4. virtio 장치 | 통과 | [Node 로그](logs/stage4-node.log), [브라우저 시리얼 로그](logs/stage4-browser-serial.log) |
| 5. 데스크톱 | 통과 | [시리얼 로그](logs/stage5-browser-serial.log), 스크린샷 `logs/stage5-1`~`5-8` |
| 6. 측정과 최적화 | 통과 | [변경별 부팅 시간](logs/stage6-boot-time.md), [네트워크별 부팅 시간](logs/stage6-network.md) |

## 1단계: CPU 코어 (2026-12-22)

- 결과: riscv-tests `d11abcf`의 `-p-` 테스트 **134/134 통과**. Node에서 `web/emulator.wasm`을 실행한 결과다.
- 소프트 FPU는 x86 하드웨어와 비교했다. 연산 15종 × 무작위 입력 150만 회, 정수 변환 200만 회에서 결과값과 예외 플래그가 모두 같다. 예외: `inf×0+qNaN`은 RISC-V와 x86의 명세가 달라 비교에서 뺐다. RMM 반올림은 x86에 없어서 이 비교로 검증되지 않는다.
- 테스트 실행기 검증: 코어의 `mulhsu`와 `sraw`에 일부러 버그를 넣자 해당 테스트 4개만 실패했다.
- 실행: `scripts/build-wasm.sh && scripts/build-riscv-tests.sh && node tests/riscv-tests.mjs --stage 1`

## 2단계: MMU, 타이머, 인터럽트, UART (2026-12-22)

- riscv-tests **246/246 통과**: 물리 주소 135개(미뤄 둔 `rv64si-p-dirty` 포함) + 가상 메모리 111개.
- 직접 쓴 베어메탈 장치 테스트 18개 통과. 같은 ELF가 QEMU `virt`에서도 18개 모두 통과하므로, 테스트 자체가 실제 규격과 맞는다.
- OpenSBI 1.7(우분투 패키지)이 부팅되어 UART, 타이머, 전원 장치, PMP 16개, Sstc를 인식한다. Buildroot로 빌드한 OpenSBI로는 3단계에서 다시 확인한다.
- 실행: `node tests/riscv-tests.mjs`, `scripts/build-bare.sh && node tests/bare.mjs`, `node tests/opensbi.mjs`
- 구현하지 않은 것: ASID(6단계에서 추가), 디버그 트리거, 하드웨어 성능 카운터(0으로 읽힘), RTC 알람.

## 3단계: 리눅스 부팅과 브라우저 터미널 (2026-12-22)

- Buildroot 2026.11로 직접 빌드한 OpenSBI 1.8.1, Linux 6.18.66, 루트 파일시스템(glibc, BusyBox)이 부팅된다.
- Node: 로그인 후 `uname`, `/proc/cpuinfo`, 4MB 파일 복사와 비교, 정수·실수 계산, `sleep`, 시계, `poweroff`까지 자동 확인.
- 브라우저(Chromium): 터미널에 실제 키 입력으로 로그인, 명령 실행, 백스페이스, `vi` 열고 닫기, `poweroff` 확인. 페이지 오류 0건.
- 부팅 시간(이 컨테이너, Xeon 2.3GHz, 최적화 전): 로그인 프롬프트까지 Node 1.3초, 브라우저 약 1.5초.
- 유휴 상태에서 Worker는 CPU를 약 1.4%만 쓴다.
- 고친 버그: virtio 공유 메모리 영역의 길이를 0으로 답해 GPU 드라이버가 실패했다. "없음"은 모든 비트가 1인 값이어야 한다.
- 실행: `scripts/build-images.sh base && node scripts/pack-images.mjs base`, `node tests/boot-shell.mjs`, `node tests/browser-shell.mjs`
- 직접 써 보기: `node node/serve.mjs` 후 브라우저로 접속, 또는 `node node/boot.mjs shell`(종료는 Ctrl-A x).
- 한계: 한글 입력(IME)은 자동 테스트하지 않았다. 브라우저는 Chromium만 확인했다.

## 4단계: virtio 장치 (2026-12-22)

- 디스크: ext4 루트를 virtio 디스크에서 부팅. 20MB 난수 파일을 쓰고 캐시를 비운 뒤 다시 읽어 체크섬 일치.
- 입력: 브라우저의 키보드, 마우스 이동, 버튼, 휠이 게스트 `/dev/input/event*`에 같은 값으로 도착.
- 화면: 게스트가 무작위 픽셀 786,432개를 쓰고, 브라우저 캔버스와 한 픽셀씩 비교해 차이 0개.
- 고친 버그: 키를 아주 빠르게 연달아 누르면 게스트 커널의 입력 버퍼가 넘쳐 글자가 사라졌다. 입력을 8ms 간격으로 나눠 넣는다.
- 알아낸 것: Linux 6.18은 `/dev/fb0`에 정확히 한 줄(4096바이트)씩 쓰면 화면을 갱신하지 않는다. QEMU에서도 똑같이 재현되므로 에뮬레이터 버그가 아니다. 데스크톱(X 서버)은 이 경로를 쓰지 않는다.
- 실행: `node tests/devices.mjs`, `node tests/browser-devices.mjs`

## 5단계: 데스크톱 (2026-12-22)

- Xorg, Fluxbox, 자체 제작 바탕화면·파일 관리자·편집기, xterm, Dillo, 계산기, 시계.
- Chromium 자동 테스트: 자동으로 뜬 데스크톱에서 메뉴 열기 → 터미널에서 명령 실행 → 창 끌어 옮기기 → 파일 관리자에서 더블클릭 → 편집 후 Ctrl+S → 메뉴로 종료. 결과는 화면이 아니라 시리얼 콘솔에서 따로 확인한다.
- 나머지 앱 실행, 창 닫기, 메뉴의 재시작도 통과.
- 메모리: 창 3개를 연 상태에서 36MB 사용(전체 246MB).
- 최적화 전 데스크톱까지 14.5초. 6단계에서 줄인다.
- 실행: `scripts/desktop.sh`(빌드), `node tests/browser-desktop.mjs`, `node tests/browser-apps.mjs`
- 한계: 네트워크와 소리 없음. 게스트에 한글 글꼴과 한글 입력기 없음. 저장한 파일은 페이지를 새로 고치면 사라진다.

## 6단계: 측정과 최적화 (2026-12-22)

- 데스크톱 첫 화면까지 **14.67초 → 1.73초**(중앙값, 기준 5회, 최종 9회). Chromium, 새 브라우저, 빈 캐시, 로컬 서버, Xeon 2.3GHz 기준이며 매번 처음부터 부팅한 값이다. 저장해 둔 상태를 불러오는 방식은 쓰지 않는다.
- 한 번에 하나씩 바꾸고 매번 쟀다. 효과가 컸던 것은 글꼴 캐시(-11.1초), 키보드 배치 미리 컴파일(-0.65초), 글꼴 설정 정리(-0.4초), 서비스를 바탕화면 뒤로 미루기(-0.3초)다. 측정값이 회차마다 0.3초쯤 흔들리므로 0.1초대 차이는 확실한 개선이라고 볼 수 없다.
- 서비스 미루기는 일을 없앤 것이 아니라 순서를 바꾼 것이다. syslogd, klogd, sysctl, 네트워크(lo), crond는 바탕화면이 뜬 직후에 시작한다.
- 실제 네트워크에서는 내려받기(약 14MB)가 시간을 좌우한다: 100Mbit/s 2.6초, 30Mbit/s 4.2초, 10Mbit/s 11.7초(서버에서 속도를 제한한 모의 측정, 각 1회).
- **JIT는 만들지 않았다.** 부팅 중 실행이 넓게 흩어져 있어(실행 시간의 80%를 덮는 데 64바이트 코드 블록 약 1,450개, 가장 무거운 함수도 3%대) 번역 비용을 되찾기 어렵다. 유휴 상태의 CPU 사용도 거의 0이다. 대신 계산이 오래 걸리는 프로그램은 초당 약 2.4억 명령(실수 연산은 1.3억)이 한계다.
- 고친 버그: 서비스를 미루자 그 출력이 로그인 화면에 섞여 4단계 테스트 2개가 실패했다. 출력을 `/var/log/services.log`로 돌리고, 데스크톱이 없는 부팅에서는 원래 순서를 지키게 했다.
- 주소 변환 캐시를 고치면서 무작위 비교 테스트(`core/tests/tlb.rs`)를 추가했다. 일부러 넣은 버그 5종을 모두 잡아낸다.
- 1~5단계 테스트를 최종 이미지로 전부 다시 돌려 통과했다. 부팅용 묶음 파일이 없거나 중간에 끊겨도 조각을 하나씩 받아 부팅된다.
- 실행: `node tests/boot-time.mjs 5`, `node tests/browser-network.mjs`, `node tests/bench.mjs`, `cd core && cargo test --release`

## 배포 (2026-12-22)

- https://2piece227.github.io/OS-Test/ : 기본 브랜치의 `web/`이 바뀌면 GitHub Actions가 자동으로 올린다(`.github/workflows/pages.yml`).
- 실제 주소를 Chromium으로 열어 데스크톱까지 3.2초(1회), 오류 0건, 터미널에서 `uname -a` 실행: [스크린샷](logs/pages-live.png)

## 배포 후 수정 (2026-12-22)

- 바탕화면 아이콘이 더블클릭에만 반응해 한 번 클릭하면 고장처럼 보였다. 이제 한 번 클릭(또는 터치)으로 열리고, 마우스를 올리면 강조되며, 여는 동안 대기 커서가 나온다. 더블클릭해도 한 번만 열린다. 테스트: `node tests/browser-click.mjs`. 파일 관리자의 파일은 그대로 더블클릭으로 연다.
- 새로 배포했을 때 브라우저 캐시의 옛 디스크 조각과 섞이지 않도록, 이미지는 매번 최신인지 서버에 확인한다.

## 처음부터 다시 빌드 (2026-12-22)

- 커밋 `c7b7910`을 새로 클론해 셸과 데스크톱 이미지를 처음부터 빌드했다(약 28분, Buildroot 소스와 내려받은 파일은 재사용). 그 이미지로 `opensbi`, `boot-shell`, `browser-shell`, `devices`, `browser-devices`, `browser-desktop`, `browser-apps`가 모두 통과했다.
