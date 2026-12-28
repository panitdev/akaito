# Local daemon · 로컬 데몬

Build on Unix with Rust and Git at `/usr/bin/git`. Run the first command at
the Akaito project root. The examples use `akaito` for the resulting binary.

Unix에서 Rust와 `/usr/bin/git`을 사용합니다. Akaito 프로젝트 루트에서
빌드하세요. 아래에서는 빌드한 실행 파일을 `akaito`로 표기합니다.

```sh
cargo build --locked -p akaito-daemon --bin akaito
./target/debug/akaito --help
```

## Pair this machine

Set the data directory before pairing and use the same directory for every
local command. The CLI uses the first configured location below. Settings
must be nonempty UTF-8. An invalid setting stops the command.

1. `AKAITO_DAEMON_DIR`
2. `$XDG_DATA_HOME/akaito`
3. `$HOME/.local/share/akaito`

Choose a short absolute path without symlinks, `..` or a `.git` path
component. Keep it outside Git checkouts: it holds this machine's
credential, which must never be committed. The CLI prints a warning if the
directory is inside a checkout and continues. It refuses to register a
repository that contains the data directory or lies inside it. For CLI
tests use a short, private `TMPDIR`.

The daemon creates the directory with mode `0700` and its SQLite
database with mode `0600`. Keep the directory private, including backups.
Unix sockets need another 18 bytes for a slash and a random name. Pairing
checks the platform limit before sending a code.

`AKAITO_SERVER` defaults to `http://localhost:3210`. For another instance,
set its canonical HTTPS origin without credentials, a path, a query or a
fragment. The [outbound WebSocket](protocol.md) requires TLS except on
loopback. No inbound network port is needed. Set `AKAITO_MACHINE_NAME` to a
display name of up to 120 characters. The default is `Akaito`.

Get a [pairing code](daemon-api.md#post-pairing-codes) from the workspace
owner. It works once within ten minutes. Use a private Bash terminal
to enter it without echoing or putting the code in process arguments.

```bash
set +x
(read -rsp 'Code? ' code && printf '\n' && printf '%s\n' "$code" | akaito pair --stdin)
```

The directory binds to one server and workspace. Only a successful exchange
stores the origin, workspace ID, machine ID and revocable token. The server
stores a hash of the token. Pairing never replaces a saved credential.
The server consumes the code before this machine saves the pairing. If the
reply is lost or saving fails, check the machine list and revoke any unused
pairing before requesting a fresh code. After revocation, use a new private
directory for a new pairing and keep the old worktrees.

## Register a repository

Run this at the root of a trusted local Git checkout with at least one commit.

```sh
akaito repo add .
```

Registration works offline and while the daemon is running. Repeating it
keeps the same ID. The daemon advertises the repository ID, directory name
and local branch name when available. The path stays local. A new checkout
starts from the registered branch's committed tip or the registered detached
commit. Uncommitted edits in your original checkout stay there.

Agents run as the daemon's OS user and may read files and use logins
available to that user. **Departments provide no security isolation.**
Keep the machine's Git author identity. Workers are instructed to include
`Akaito-Agent`, `Akaito-Issue` and `Akaito-Run` trailers with the corresponding
IDs in each commit. Each issue keeps its linked checkout under `worktrees/`
in the data directory. Preserve dirty worktrees and unmerged commits.
Akaito never automatically deletes, pushes or merges this work.

## Run in the background

On Linux with systemd, install the daemon as a user service after pairing.
Set `AKAITO_CODEX_BIN` to also offer [Codex](codex.md).

```sh
AKAITO_CODEX_BIN="$(command -v codex)" akaito service install
```

This writes `~/.config/systemd/user/akaito.service`, starts the daemon and
starts it again at each login. The service keeps the data directory, `PATH`,
`CODEX_HOME` and Codex path from this command. Run it again after changing
one or replacing the executable. That restarts the daemon and interrupts
running work. `AKAITO_FAKE_SCRIPT` applies only to `akaito run`.

Read the log with `journalctl --user -u akaito`. To remove the service, run
`systemctl --user disable --now akaito` and delete the file. It stops when
you log out unless you enable lingering with `loginctl enable-linger`.

## Run in the foreground

Without systemd, keep this command running in a terminal after pairing.

```sh
akaito run
```

The [foreground daemon](driver.md) uses the saved server origin, checks
the socket path and holds an exclusive lock on this data directory. By
default it offers only the [fake runtime](fake.md). With
`AKAITO_FAKE_SCRIPT` unset, the demo streams bilingual replies and
simulated progress without editing files or executing commands.

To script the fake, set `AKAITO_FAKE_SCRIPT` to the nonblank UTF-8 path of
a local JSON file. Relative paths start at the directory where you launch
`akaito run`. The daemon loads the file once at startup. Invalid settings
stop startup. Use a disposable workspace because scripted tool calls can
create issues and change real workspace data.

To also offer [Codex](codex.md), use the absolute path to a trusted
installed executable. Replace the example path with your own.

```sh
AKAITO_CODEX_BIN=/usr/local/bin/codex akaito run
```

An installation symlink is fine. Invalid paths stop startup. Choose Codex
for the department to run real jobs with its existing login. Fake jobs
still use the demo or script. Restart without `AKAITO_CODEX_BIN` to return
to fake only. The executable path stays on this machine.

The daemon reconnects after network outages. Local work can continue while
offline. Revocation or a rejected login ends the process with an error.
To stop a run, request Stop and wait for confirmation. Ctrl+C ends the
foreground process abruptly. Restart with `akaito run` and the same data
directory for [journal recovery](journal.md). A fake run cut short by a
process exit is reported as interrupted. Uncertain ownership stays reserved.
Interrupted and unknown runs never restart automatically.

`akaito mcp` is the internal [stdio relay](mcp.md). Only the relay child
receives its socket and local secret. Keep them out of command lines and
logs. The relay uses stdout exclusively for protocol traffic.

## 기기 연결

기기를 연결하기 전에 데이터 디렉터리를 정하고 모든 로컬 명령에서 같은
경로를 사용하세요. 다음 순서로 처음 설정된 위치를 사용합니다. 빈 값이나
잘못된 UTF-8을 지정하면 명령이 중단됩니다.

1. `AKAITO_DAEMON_DIR`
2. `$XDG_DATA_HOME/akaito`
3. `$HOME/.local/share/akaito`

짧은 절대 경로를 선택하세요. 경로에 심볼릭 링크, `..`, `.git`을 사용할 수
없습니다. 이 기기의 인증 정보가 들어 있어 커밋되면 안 되므로 Git 저장소 밖에
두세요. 저장소 안에 있으면 경고를 출력하고 계속 진행합니다. 데이터 디렉터리를
포함하거나 그 안에 있는 저장소는 등록할 수 없습니다. CLI 테스트용 `TMPDIR`은
짧은 소유자 전용 경로로 설정하세요.

데몬이 디렉터리를 `0700`, SQLite 파일을 `0600` 권한으로
만듭니다. 백업도 소유자만 접근할 수 있게 보호하세요. Unix 소켓 경로에는
슬래시와 임의의 이름을 위해 18바이트가 더 필요합니다. 코드를 보내기 전에
운영체제의 경로 길이 제한을 확인합니다.

`AKAITO_SERVER`의 기본값은 `http://localhost:3210`입니다. 다른 서버를
사용하려면 인증 정보, 경로, 쿼리, 프래그먼트가 없는 HTTPS 원본 주소를
지정하세요. [WebSocket](protocol.md)은 데몬에서 서버로 연결되며 루프백
외에는 TLS가 필요합니다. 수신 포트를 열 필요가 없습니다.
`AKAITO_MACHINE_NAME`은 최대 120자의 기기 표시 이름이며 기본값은
`Akaito`입니다.

작업 공간 소유자가 발급한 최신 [연결 코드](daemon-api.md#post-pairing-codes)를
비공개 Bash 터미널에서 입력하세요. 코드는 10분 동안 한 번만 사용할 수 있습니다.
다음 명령은 코드를 화면에 표시하거나 프로세스 인자에 남기지 않습니다.

```bash
set +x
(read -rsp '연결 코드? ' code && printf '\n' && printf '%s\n' "$code" | akaito pair --stdin)
```

하나의 디렉터리는 하나의 서버와 작업 공간에 연결됩니다. 연결에 성공하면
서버 주소, 작업 공간 ID, 기기 ID, 취소 가능한 토큰을 저장합니다. 서버에는
토큰의 해시만 저장됩니다. 기존 연결 정보는 덮어쓰지 않습니다. 이 기기에 연결
정보가 저장되기 전에 서버에서 코드가 사용됩니다. 응답을 받지 못했거나 저장에
실패했다면 기기 목록에서 사용하지 않는 연결을 해제한 후 새 코드를 발급받으세요.
연결을 해제한 뒤에는 기존 작업 트리를 보관하고 새 전용 디렉터리에서 다시
연결하세요.

## 저장소 등록

커밋이 하나 이상 있는 신뢰할 수 있는 로컬 Git 저장소의 루트에서
`akaito repo add .`을 실행하세요. 오프라인이거나 데몬이 실행 중이어도
등록할 수 있습니다. 다시 등록해도 ID는 유지됩니다. 데몬은 저장소 ID와
디렉터리 이름, 로컬 브랜치가 있으면 그 이름을 서버에 알립니다. 경로는
기기에만 저장됩니다. 새 작업 트리는 등록된 브랜치의 최신 커밋에서 시작합니다.
브랜치에 연결되지 않은 상태에서 등록했다면 당시 커밋을 사용합니다. 커밋하지
않은 변경 사항은 원래 작업 트리에 그대로 남습니다.

에이전트는 데몬을 실행한 운영체제 사용자의 권한으로 파일을 읽고 기존 로그인을
사용할 수 있습니다. **부서는 보안 경계가 아닙니다.** 기기에 설정된 Git 작성자
정보를 유지하세요. 작업자는 커밋마다 `Akaito-Agent`, `Akaito-Issue`,
`Akaito-Run` 트레일러에 각 ID를 기록하도록 지시받습니다. 이슈별 작업 트리는
데이터 디렉터리의 `worktrees/`에 유지됩니다. 커밋하지 않은 변경 사항이나
병합하지 않은 커밋이 있다면 작업 트리를 보관하세요. Akaito가 자동으로
삭제하거나 푸시하거나 병합하지 않습니다.

## 백그라운드 실행

systemd를 사용하는 Linux에서는 기기를 연결한 후 데몬을 사용자 서비스로
등록하세요. [Codex](codex.md)도 사용하려면 `AKAITO_CODEX_BIN`을 설정하세요.

```sh
AKAITO_CODEX_BIN="$(command -v codex)" akaito service install
```

`~/.config/systemd/user/akaito.service`를 만들고 데몬을 시작합니다. 이후 로그인할
때마다 자동으로 시작됩니다. 이 명령을 실행할 때의 데이터 디렉터리, `PATH`,
`CODEX_HOME`, Codex 경로를 저장하므로 값을 바꾸거나 실행 파일을 교체했다면 다시
실행하세요. 이때 데몬이 재시작되어 진행 중인 작업이 중단됩니다.
`AKAITO_FAKE_SCRIPT`는 `akaito run`에만 적용됩니다.

로그는 `journalctl --user -u akaito`로 확인하세요. 서비스를 제거하려면
`systemctl --user disable --now akaito`를 실행하고 파일을 삭제하세요. 로그아웃하면
서비스도 종료됩니다. 계속 실행하려면 `loginctl enable-linger`를 사용하세요.

## 포그라운드 실행

systemd가 없는 환경에서는 기기를 연결한 후 터미널에서 `akaito run`을 실행하고 터미널을 열어 두세요.
[포그라운드 데몬](driver.md)은 저장된 서버 주소를 사용하고 소켓 경로를 확인한 뒤
데이터 디렉터리를 독점 잠금합니다. 기본적으로 [모의 런타임](fake.md)만
제공합니다. `AKAITO_FAKE_SCRIPT`를 설정하지 않으면 기본
예시가 한국어와 영어로 답변과 모의 진행 상황을 전송합니다. 파일을 수정하거나
명령을 실행하지 않습니다.

모의 동작을 지정하려면 `AKAITO_FAKE_SCRIPT`에 로컬 JSON 파일의 UTF-8 경로를
설정하세요. 공백만 있는 값은 사용할 수 없습니다. 상대 경로의 기준은
`akaito run`을 실행한 디렉터리입니다. 파일은 시작할 때 한 번 읽습니다.
설정이 잘못되면 실행을 중단합니다. 스크립트의 도구 호출은 실제로 이슈를
만들거나 작업 공간의 데이터를 변경할 수 있으므로 테스트용 작업 공간을 사용하세요.

[Codex](codex.md)도 사용하려면 다음 예시의 경로를 이 기기에 설치된 신뢰할
수 있는 실행 파일의 절대 경로로 바꾸세요.

```sh
AKAITO_CODEX_BIN=/usr/local/bin/codex akaito run
```

실행 파일을 가리키는 심볼릭 링크도 사용할 수 있습니다. 잘못된 경로를 지정하면
데몬이 시작되지 않습니다. 부서에서 Codex를 선택하면 기존 로그인으로 실제 작업을
실행합니다. 모의 런타임은 계속 예시나 스크립트를 사용합니다. 모의 런타임만
사용하려면 `AKAITO_CODEX_BIN`을 해제하고 데몬을 다시 시작하세요. 실행 파일
경로는 서버로 전송하지 않습니다.

네트워크가 끊겨도 로컬 작업은 계속될 수 있으며 데몬은 다시 연결을 시도합니다.
연결 권한이 취소되거나 인증이 거부되면 오류를 표시하고 종료합니다. 실행 중인
작업을 멈추려면 중지를 요청하고 확인을 기다리세요. Ctrl+C를 누르면 데몬이
즉시 종료됩니다. 같은 데이터 디렉터리로 `akaito run`을 다시 실행하면
[실행 기록을 복구](journal.md)합니다. 프로세스 종료로 멈춘 모의 실행은
중단 상태로 보고됩니다. 소유권이 불확실한 작업은 예약을 유지합니다.
중단되거나 상태를 알 수 없는 실행은 자동으로 다시 시작하지 않습니다.

`akaito mcp`는 내부용 [표준 입출력 중계 명령](mcp.md)입니다. 소켓 경로와
로컬 인증 정보는 중계 프로세스에만 전달하며 명령줄이나 로그에 남기지 마세요.
표준 출력은 프로토콜 통신에만 사용합니다.
