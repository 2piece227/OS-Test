# RVWEB

브라우저 탭에서 부팅되는 RISC-V 리눅스 데스크톱. RV64GC 에뮬레이터는 Rust로 처음부터 작성해 WebAssembly로 컴파일했고, 펌웨어·커널·루트 파일시스템은 Buildroot로 빌드했다.

**바로 써 보기: https://2piece227.github.io/OS-Test/** (처음 열 때 약 14MB를 내려받는다)

![데스크톱](logs/stage5-8-apps.png)

## 실행

완성된 이미지가 저장소에 들어 있어 빌드 없이 바로 켤 수 있다. Node.js 22에서 확인했다.

```sh
node node/serve.mjs          # http://127.0.0.1:8080/ 을 브라우저로 연다
node node/boot.mjs shell     # 브라우저 없이 터미널에서 부팅 (종료: Ctrl-A x)
```

`web/` 폴더는 정적 파일뿐이므로 아무 정적 웹 서버에나 올릴 수 있다. `index.html`을 파일로 직접 열면 동작하지 않는다.

## 알아 둘 점

- 저장한 파일은 페이지를 새로 고치면 사라진다.
- 네트워크, 소리, 한글 글꼴과 한글 입력기는 없다.
- Chromium에서만 시험했다.

## 테스트

```sh
node tests/boot-shell.mjs        # Node에서 리눅스 부팅
node tests/devices.mjs           # 디스크, 입력, 화면
node tests/browser-desktop.mjs   # Playwright로 데스크톱 조작
node tests/boot-time.mjs 5       # 부팅 시간
```

CPU 테스트(`riscv-tests`, `bare`, `opensbi`)는 아래 빌드가 먼저 필요하다. 단계별 목록과 결과는 [PROGRESS.md](PROGRESS.md)에 있다.

## 빌드

```sh
scripts/build-wasm.sh            # 에뮬레이터 (Rust, wasm32-unknown-unknown)
scripts/build-riscv-tests.sh     # riscv-tests
scripts/build-bare.sh            # 장치 테스트와 벤치마크
scripts/build-images.sh base && node scripts/pack-images.mjs base   # 셸 이미지
scripts/desktop.sh               # 데스크톱 이미지
```

## 문서

[PLAN.md](PLAN.md) 설계 · [NOTES.md](NOTES.md) 핵심 개념 · [PROGRESS.md](PROGRESS.md) 진행 상황과 증거
