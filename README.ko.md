# Akaito

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/brand/wordmark-dark.svg">
  <img src="design/brand/wordmark.svg" alt="" width="240">
</picture>

[English](README.md)

부서 코디네이터와 대화하는 동안 작업자들은 내 머신에서 이슈별로 별도의 Git
작업 트리를 사용합니다. 각 이슈에서 작업자의 이름과 작업 내역을 확인할 수
있습니다. 첫 실습은 모델 계정 없이 시뮬레이션으로 진행합니다.

## CLI 설치하기

`akaito` CLI는 에이전트가 작업할 머신에서 실행합니다. 릴리스는 Linux x86-64와
ARM64를 지원합니다.

```bash
curl -fsSL https://github.com/panitdev/akaito/releases/latest/download/install.sh | sh
```

스크립트는 내려받은 파일을 검증한 뒤 `sudo`로 `apt` 또는 `pacman` 패키지를
설치합니다. 다른 배포판에서는 정적 바이너리를 `~/.local/bin`에 설치하며,
Git이 `/usr/bin/git`에 있어야 합니다. 다시 실행하면 업그레이드합니다.

직접 설치하려면 [최신 릴리스](https://github.com/panitdev/akaito/releases/latest)에서
패키지를 내려받으세요.

```bash
sudo apt install ./akaito_*_amd64.deb            # Debian, Ubuntu
sudo pacman -U ./akaito-*-x86_64.pkg.tar.zst     # Arch
```

서버는 아래 안내에 따라 소스에서 빌드합니다.

## 새로 복제한 저장소에서 빌드하기

Linux 일반 사용자로 Bash 터미널 두 개를 열고 각각 프로젝트 루트로 이동하세요.
C 컴파일러와 링커, Cargo를 포함한 Rust(에디션 2024), `/usr/bin/git`에 설치된
Git, Bun, Node.js가 필요합니다. Linux x86-64에서 Rust 1.101.0 nightly,
Git 2.56.1, Bun 1.4.3, Node 26.15.1을 사용했습니다. 최소 버전과 다른
플랫폼은 확인하지 않았습니다.

```bash
(cd web && bun install --frozen-lockfile && bun run build) &&
  cargo build --workspace --locked
```

예시에서는 `web/dist`와 Cargo 기본 출력 경로인 `target/debug`를 사용합니다.
SQLite 데이터베이스 생성과 마이그레이션은 자동으로 진행됩니다.

임시 디렉터리는 심볼릭 링크가 없는 Git 저장소 밖의 짧은 절대 경로로 정하세요.
다른 위치를 쓰려면 두 터미널에서 `TMPDIR`을 설정하세요. 재시작할 때를 위해 아래에서 출력되는 경로를 기록해 두세요.
운영체제가 임시 파일을 삭제할 수 있으므로 실제 작업에는 소유자만 접근할 수
있는 영구 저장소를 사용하세요.

## 터미널 1에서 서버 시작하기

로그인에 쓰는 비밀 값(페퍼)은 32바이트 이상의 무작위 데이터로 생성합니다.
인스턴스마다 한 번만 만들고 재시작할 때도 같은 값을 사용하세요.

```bash
set +x
umask 077
state=$(mktemp -d "${TMPDIR:-/tmp}/ak.XXXXXXXX") &&
  node -e '
    const secret = require("node:crypto").randomBytes(32).toString("hex")
    require("node:fs").writeFileSync(process.argv[1], secret, { flag: "wx", mode: 0o600 })
  ' "$state/pepper" &&
  printf 'state=%s\n' "$state"
```

아래 명령으로 서버를 실행한 채로 두세요. 재시작할 때는 `state`를 기존 경로로
설정하고 이 명령만 다시 실행하세요. `app.db`와 `auth.db`는 웹 빌드 디렉터리
밖에 보관하세요.

```bash
set +x
umask 077
AKAITO_BIND=127.0.0.1:3210 \
AKAITO_ORIGIN=http://localhost:3210 \
AKAITO_WEB_DIR="$PWD/web/dist" \
AKAITO_DATA_DIR="${state:?}/server" \
AKAITO_PEPPER="$(<"$state/pepper")" \
  ./target/debug/akaito-server
```

1. 서버가 호스트와 출처를 검사하므로 [http://localhost:3210](http://localhost:3210)
   주소를 그대로 사용하세요. 브라우저에서 쿠키를 허용하세요.
2. **계정 만들기**를 선택하고 `mina`와 같은 사용자 이름을 입력한 후 **계속**을
   누르세요. 다른 곳에서 쓰지 않는 비밀번호를 정하고 **계정 만들기**를 누르면
   로그인됩니다. 다음 로그인에도 같은 사용자 이름과 비밀번호를 사용하세요.
3. 워크스페이스 이름으로 `Studio`를 입력하고 **워크스페이스 만들기**,
   **워크스페이스 열기**, **코드 생성**을 차례로 선택하세요. 가장 최근에
   생성한 코드만 10분 이내에 한 번 사용할 수 있습니다.

## 서버 코디네이터 사용하기 (선택)

기본적으로 코디네이터는 머신에서 실행됩니다. 머신이 오프라인일 때도 답변을
받으려면 서버의 `AKAITO_SECRET_KEY`에 무작위 32바이트를 64자리 16진수로
지정하세요. 로그인용 페퍼와 별도로 보관하고 재시작할 때 같은 값을 사용하세요.
업그레이드 전에 데이터베이스를 백업하세요.

소유자는 [서버 코디네이터 API](docs/server-coordinator.md)로 OpenAI 또는
Anthropic 키를 등록하고 부서마다 모델을 선택할 수 있습니다. 대화와 이슈
내용이 해당 업체로 전송될 수 있으며 비용은 키 소유자가 부담합니다. 작업자는
계속 머신에서 실행됩니다. 부서 설정의 **코디네이터**에서 **서버에서 실행**을
선택하고 제공업체와 키를 등록한 뒤 모델을 선택하거나 ID를 입력하세요.
같은 화면의 **API 키 관리**에서 워크스페이스 키를 교체하거나 삭제할 수 있습니다.

## 터미널 2에서 머신 연결하고 실행하기

비공개 터미널에서 입력 요청이 나타나면 코드만 입력하세요. 다음 Bash 명령은
코드를 셸 기록이나 프로세스 인자에 남기지 않습니다.

```bash
set +x
umask 077
unset AKAITO_CODEX_BIN AKAITO_FAKE_SCRIPT
machine=$(mktemp -d "${TMPDIR:-/tmp}/ak-local.XXXXXXXX") &&
  printf 'machine=%s\n' "$machine"
daemon="$PWD/target/debug/akaito"
export AKAITO_DAEMON_DIR="${machine:?}/daemon"
(
  read -rsp '연결 코드? ' code && printf '\n' &&
    printf '%s\n' "$code" | AKAITO_SERVER=http://localhost:3210 "$daemon" pair --stdin
)
```

**기기를 연결했습니다**라는 메시지가 나오면 실습용 Git 저장소를 새로 만들고
첫 커밋을 추가하세요. 등록 명령은 신뢰할 수 있는 저장소의 루트에서 실행합니다.
데몬은 실행한 채로 두세요.

```bash
mkdir "${machine:?}/demo" &&
  (
    cd "$machine/demo" &&
      git init --initial-branch=main --template= . &&
      printf 'Hello\n' > hello.txt &&
      git add hello.txt &&
      git -c user.name=Demo -c user.email=demo@example.invalid commit -m "Initial example" &&
      "$daemon" repo add .
  ) &&
  "$daemon" run
```

재시작할 때는 `machine`, `daemon`, `AKAITO_DAEMON_DIR`를 기존 값으로 설정한
뒤 `"$daemon" run`을 실행하세요. 전용 디렉터리 하나는 워크스페이스 하나에
연결됩니다. 인증 정보가 담긴 `daemon.db`와 백업을 보호하세요. **머신**에서
연결을 해제할 수 있습니다. 자세한 내용은 [데몬 안내서](docs/daemon.md)를
참고하세요.

## 이슈 실행해 보기

1. **온라인**과 **등록됨**이 표시되면 **만들기**를 누르세요. 부서 이름으로
   `Backend`를 입력하고 저장소 `demo`와 에이전트 **시뮬레이션**을 선택한 뒤
   **부서 만들기**를 누르세요.
2. 채팅에 메시지를 보내세요. 기본 시뮬레이션은 답변만 보냅니다. 이슈를 열거나
   승인을 요청하거나 명령을 실행하거나 파일을 수정하지 않습니다. 서버에는 메시지가
   기록되며 데몬은 실제 작업 트리를 만듭니다.
3. **새 이슈**를 선택하세요. 휴대폰에서는 **이슈**를 먼저 누르세요. 제목을
   입력하고 **이슈 만들기**, **시작**을 차례로 선택하세요. 작업자의 실행 기록을
   펼쳐 진행 상황과 결과를 확인하세요. 채팅에도 이슈 링크가 있는 알림이 옵니다.
4. **중지**를 누르면 취소를 요청합니다. 중지 확인을 기다리세요. **계속**은
   같은 작업자와 작업 트리를 유지합니다. **새로 시작**은 작업자를 바꾸고
   파일은 유지합니다. 이전 세션 기록을 복구하지 못하면 화면에 표시됩니다.

승인 과정도 보려면 새 테스트 워크스페이스에서 데몬을 시작할 때
`AKAITO_FAKE_SCRIPT`에 [예시 JSON](docs/fake.md) 파일 경로를 지정하세요.
스크립트의 도구 호출은 **실제로 이슈를 만들고 워크스페이스 데이터를 변경합니다**.

## 네이티브 앱

위에서 만든 계정, 워크스페이스, 부서를 그대로 사용합니다. 같은 서버 주소를
입력하고 사용자 이름과 비밀번호로 로그인하세요. 채팅,
이슈, 승인 내역은 웹 앱과 공유됩니다. 저장소가 있는 머신에서 별도의 데몬을
실행해야 합니다.

### GPUI 데스크톱

Akaito는 로그인한 서버에서만 사용할 세션을 Linux Secret Service(GNOME 키링
또는 KWallet)에 저장합니다. 비밀번호는 저장하지 않습니다. 앱을 다시 열면
서버에서 세션을 확인한 뒤 마지막 워크스페이스를 엽니다. 세션은 서버가 정한
쿠키 만료 시점까지 유지되며 보통 7일입니다. 보안 저장소가 잠겨 있거나
사용할 수 없으면 앱을 닫을 때 로그아웃된다는 안내가 표시됩니다.

서버에 연결할 수 없을 때는 **다시 시도**를 선택하면 세션이 유지됩니다.
**로그아웃**을 선택하면 오프라인에서도 이 기기에서 세션을 삭제합니다.
서버에서도 세션을 해지하려면 연결이 필요합니다. 공용 컴퓨터에서는 앱을
닫기 전에 로그아웃하세요.

Linux에서 그래픽 드라이버, Fontconfig, FreeType, XKB와 Wayland 또는 X11
라이브러리가 있는 그래픽 환경을 사용하세요. 프로젝트 루트에서 실행합니다.

```bash
cargo build --release --locked -j 4 --manifest-path desktop/Cargo.toml
"${CARGO_TARGET_DIR:-desktop/target}/release/akaito-desktop"
```

새 머신을 연결하려면 **기기**에서 CLI 경로 입력란에
`realpath target/debug/akaito`의 출력값을 붙여 넣으세요. **CLI 설치**를 누르면
로컬 실행 파일을 `~/.local/bin/akaito`에 복사합니다. 기존 파일은 덮어쓰지
않습니다. **연결 코드 발급**, **이 기기 연결**을 차례로 선택하고 신뢰하는
저장소의 절대 경로를 입력한 다음 **저장소 등록**, **데몬 시작**을 누르세요.
CLI에 `AKAITO_DAEMON_DIR` 설정이 적용됩니다. 데몬이 이미 실행 중이면 이 단계를
건너뛰세요.

시작할 때 GNOME 애니메이션 설정을 읽습니다. 다른 데스크톱 환경에서는 앱의
**동작 줄이기**를 사용하세요.

데스크톱은 Charlotte GPUI의 Labs 기능을 사용합니다. 처음 빌드할 때는
Git과 GitHub에 고정된 리비전에 대한 접근이 필요합니다. 워크스페이스
메뉴에서 언어, 테마, 동작을 바꿀 수 있습니다. Enter는 전송, Shift+Enter는
줄바꿈입니다. X11에서 Fcitx5 한글 입력기를 쓰면 Enter 한 번으로 마지막
글자의 조합을 끝내고 메시지 전체를 한 번 전송할 수 있습니다.
읽지 않은 답변 수에는 안내가 포함되지 않습니다. 대화로 돌아오면 읽던 위치가
복원되기 전에 첫 부분이 잠깐 보일 수 있습니다. [데스크톱 검사 결과](PROGRESS.md#desktop-acceptance)를 참고하세요.

### Android용 Jetpack Compose 앱

`JAVA_HOME`은 JDK 21 경로로, `ANDROID_HOME`은 플랫폼 36.1과 빌드 도구
36.1.0이 있는 Android SDK 경로로 설정하세요. Gradle 래퍼는 프로젝트에
포함되어 있습니다.

```bash
(cd android && ./gradlew assembleDebug)
```

휴대전화에 `android/build/outputs/apk/debug/akaito-debug.apk`를 설치하세요.
휴대전화에서 접속할 수 있는 HTTPS 서버 주소를 입력하세요. 휴대전화에서
루프백 주소는 휴대전화 자체를 가리킵니다.

### 네이티브 앱 검증하기

먼저 위 안내에 따라 서버, 웹 앱, CLI를 빌드하세요. 프로젝트 루트에서 다음
명령을 하나씩 실행합니다. 연동 테스트마다 별도의 서버, 계정, Git 저장소와
스크립트로 동작하는 모의 데몬을 사용합니다. 클라이언트가 종료되면 채팅,
이슈, 승인과 두 번의 실행에 기록된 행위자를 확인합니다.

```bash
cargo test --manifest-path desktop/Cargo.toml --locked
scripts/native-flow cargo run --manifest-path desktop/Cargo.toml --locked --example native_flow
(cd android && ./gradlew lintDebug testDebugUnitTest)
scripts/native-flow android/gradlew -p android testDebugUnitTest --tests dev.akaito.LiveTest
```

## Codex 사용하기

**부서는 보안 경계가 아닙니다.** 에이전트는 데몬을 실행한 운영체제 사용자
권한으로 동작하며 해당 사용자의 파일을 읽고 기존 로그인을 사용할 수 있습니다.

실행 중인 작업이 없을 때 Ctrl+C로 데몬을 종료하세요. 터미널 2에서 신뢰할 수
있는 Codex CLI의 절대 경로를 지정해 이번 실행에만 활성화하세요. Codex는
자체 로그인 정보를 사용하며 모델 사용량이 발생할 수 있습니다.

```bash
codex_bin=$(command -v codex) && AKAITO_CODEX_BIN="$codex_bin" "$daemon" run
```

**부서 설정**에서 **Codex**를 선택하고 저장하세요. 코디네이터가 스스로 이슈를
만들고 시작할 수 있습니다. **확인 필요** 또는 대화에서 명령, 파일, 도구 요청을
하나씩 검토한 후 **한 번 허용** 또는 **거부**를 선택하세요. 응답이 없으면 만료
시 거부됩니다. 런타임이 승인을 요청한 작업만 표시됩니다. Codex는
`workspace-write` 샌드박스를 사용합니다. [app-server 연동](docs/codex.md)은
0.180.0에서 확인했습니다. `opencode`는 프로토콜에 예약된 ID이며 OpenCode
어댑터는 없습니다.

## 운영 시 주의 사항

- 인스턴스 하나에서 여러 계정을 사용할 수 있습니다. v1에서는 워크스페이스마다
  소유자가 한 명이며 서버가 워크스페이스별로 데이터를 격리합니다. 프롬프트, 진행
  상황과 결과가 전송되므로 신뢰할 수 있는 서버를 사용하세요.
- 신뢰하는 저장소만 등록하세요. `git -C "$machine/demo" worktree list`로
  `$AKAITO_DAEMON_DIR/worktrees/`에 보관된 작업 트리를 찾아 검토하세요.
  커밋하지 않은 변경 사항과 병합하지 않은 브랜치를 보존하세요. Akaito가 이 작업을
  자동으로 삭제하거나 푸시하거나 병합하지 않습니다.
- 오프라인이거나 연결을 해제한 머신에서도 작업이 계속될 수 있습니다. 머신에서 직접
  확인하세요. `interrupted`와 `unknown` 상태의 실행은 자동으로 재시작하거나
  재배정하지 않습니다. 중단된 작업은 직접 이어서 시작하세요. 상태를 알 수 없는
  동안에는 해당 세션과 작업 트리를 다른 실행에 할당할 수 없습니다.
- 직접 호스팅할 때도 같은 서버를 인스턴스마다 한 프로세스만 실행하세요. 외부에서
  접속할 때는 신뢰하는 프록시에서 TLS를 종료하고 `AKAITO_ORIGIN`과 머신 연결용
  `AKAITO_SERVER`에 경로 없는 동일한 공개 HTTPS 주소를 지정하세요. 프록시가
  공개 `Host`를 유지하고 [`/daemon/v1/link`](docs/protocol.md)의 WebSocket
  업그레이드를 전달하도록 하세요. 백엔드는 외부에 직접 노출하지 마세요. 데몬이
  서버로 연결하며 공개 주소에는 루프백에서만 HTTP를 사용할 수 있습니다.
- 기본값은 회원가입이 열린 내장 Pyratite입니다. 기존 Pyratite 서버를 사용하려면
  `AKAITO_PYRATITE_URL`에 HTTP 또는 HTTPS 기본 주소(예: `http://surge:3000`)를,
  `AKAITO_PYRATITE_TOKEN`에 `introspect`와 `browser_proxy` 권한이 있는 비공개
  서비스 토큰을 함께 지정하세요. 주소에는 사용자 정보, 쿼리, 프래그먼트를
  넣지 마세요. 계정과 회원가입은 해당 서버에서 관리합니다. Akaito는
  `AKAITO_PEPPER`를 무시하고 `auth.db`를 만들거나 열지 않습니다. 인증 방식을
  바꾸면 사용자 ID가 달라져 기존 워크스페이스가 새 계정으로 이전되지 않습니다.
- 프록시만 서버에 접근할 수 있다면 `AKAITO_TRUST_PROXY=1`로 설정하세요.
  로그인 시도 횟수를 제한할 때 `X-Forwarded-For`의 마지막 주소를 사용합니다.

## 검증하기

다시 빌드하기 전에 서버를 중지하세요. rustfmt와 Clippy를 설치하고 Chromium
샌드박스를 켜 두세요. Playwright는 `PLAYWRIGHT_CHROMIUM_EXECUTABLE`에 지정한
경로, `/usr/bin/chromium`, Playwright로 설치한 브라우저 순으로 사용합니다.
Unix 소켓과 4176을 포함한 루프백 포트를 사용할 수 있어야 합니다. 4176은
`AKAITO_TEST_PORT`로 변경할 수 있습니다.

```bash
scratch=$(mktemp -d "${TMPDIR:-/tmp}/ak-test.XXXXXXXX") &&
  TMPDIR="$scratch" ./scripts/check
```

포맷, 린트, 빌드, Rust 테스트와 로컬 서버 및 데몬 연동을 포함한 브라우저
테스트를 실행합니다. 런타임은 모의 실행입니다.
별도의 [실제 Codex 검증](docs/codex.md#m5-proof)에는 실습용 저장소와 기존
로그인이 필요하며 승인 요청을 직접 검토해야 합니다.

## 라이선스

[Apache-2.0](LICENSE)
