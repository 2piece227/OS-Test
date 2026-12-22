# 진행 상황

| 단계 | 상태 | 증거 |
|---|---|---|
| 1. CPU 코어 | 통과 | [logs/stage1-riscv-tests.log](logs/stage1-riscv-tests.log), [logs/stage1-fpu.log](logs/stage1-fpu.log) |
| 2. MMU, 타이머, 인터럽트, UART | 통과 | [riscv-tests](logs/stage2-riscv-tests.log), [장치](logs/stage2-bare.log), [OpenSBI](logs/stage2-opensbi.log) |
| 3. 리눅스 부팅, 터미널 | 통과 | [Node 부팅 로그](logs/stage3-node-boot.log), [브라우저 시리얼 로그](logs/stage3-browser-serial.log), [스크린샷](logs/stage3-browser.png) |
| 4. virtio 장치 | 통과 | [Node 로그](logs/stage4-node.log), [브라우저 시리얼 로그](logs/stage4-browser-serial.log) |
| 5. 데스크톱 | 통과 | [시리얼 로그](logs/stage5-browser-serial.log), 스크린샷 `logs/stage5-1`~`5-8` |
| 6. 측정과 최적화 | 진행 중 | |

## 1단계: CPU 코어 (2026-12-22)

- 결과: riscv-tests `d11abcf`의 `-p-` 테스트 **134/134 통과**. Node에서 `web/emulator.wasm`을 실행한 결과다.
- 소프트 FPU는 x86 하드웨어와 비교했다. 연산 15종 × 무작위 입력 150만 회, 정수 변환 200만 회에서 결과값과 예외 플래그가 모두 같다. 예외: `inf×0+qNaN`은 RISC-V와 x86의 명세가 달라 비교에서 뺐다. RMM 반올림은 x86에 없어서 이 비교로 검증되지 않는다.
- 테스트 실행기 검증: 코어의 `mulhsu`와 `sraw`에 일부러 버그를 넣자 해당 테스트 4개만 실패했다.
- 실행: `scripts/build-wasm.sh && scripts/build-riscv-tests.sh && node tests/riscv-tests.mjs --stage 1`

## 2단계: MMU, 타이머, 인터럽트, UART (2026-12-22)

- riscv-tests **246/246 통과**: 물리 주소 135개(미뤄 둔 `rv64si-p-dirty` 포함) + 가상 메모리 111개.
- 직접 쓴 베어메탈 장치 테스트 18개 통과. 같은 ELF가 QEMU `virt`에서도 18개 모두 통과하므로, 테스트 자체가 실제 규격과 맞는다.
- OpenSBI 1.7(우분투 패키지)이 부팅되어 UART, 타이머, 전원 장치, PMP 16개, Sstc를 인식한다. Buildroot로 빌드한 OpenSBI로는 3단계에서 다시 확인한다.
- 실행: `node tests/riscv-tests.mjs`, `scripts/build-bare.sh && node tests/bare.mjs`, `node tests/opensbi.mjs <fw_jump.bin>`
- 구현하지 않은 것: ASID(항상 0), 디버그 트리거, 하드웨어 성능 카운터(0으로 읽힘), RTC 알람.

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
