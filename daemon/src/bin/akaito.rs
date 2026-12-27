use std::{
    env,
    io::{self, BufRead, ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

use akaito_daemon::{
    Error, Pairing, Store, driver, git,
    link::Link,
    runtime::{Config, fake, mcp},
    server_origin,
};
use akaito_protocol::{Client, ErrorCode, Server};

const HELP: &str = "Akaito · Local daemon / 로컬 데몬

  akaito pair --stdin  Read the pairing code from standard input.
                       표준 입력에서 연결 코드를 읽어 기기를 연결합니다.
  akaito repo add .  Register the current Git root locally.
                     현재 Git 루트 디렉터리를 이 기기에 등록합니다.
  akaito run         Run the daemon in the foreground (fake by default).
                     데몬을 포그라운드에서 실행합니다. 기본값은 모의 런타임입니다.
  akaito mcp         Relay runtime stdio (internal).
                     런타임 표준 입출력을 중계합니다(내부용).
  akaito --help      Show this help. 이 도움말을 표시합니다.
  akaito --version   Show the version. 버전을 표시합니다.

AKAITO_SERVER        Server origin / 서버 주소 (http://localhost:3210)
AKAITO_MACHINE_NAME  Display name / 기기 표시 이름 (Akaito)
AKAITO_DAEMON_DIR    Private absolute path outside checkouts.
                     저장소 밖의 소유자 전용 절대 경로를 사용하세요.
                     $XDG_DATA_HOME/akaito
                     $HOME/.local/share/akaito (fallback / 대체 경로)
AKAITO_FAKE_SCRIPT   Optional local JSON file for run (default demo).
                     모의 실행용 로컬 JSON 파일입니다. 생략하면 기본 예시를 실행합니다.
AKAITO_CODEX_BIN     Enable Codex with the absolute path to a trusted local executable.
                     Codex를 사용하려면 신뢰하는 로컬 실행 파일의 절대 경로를 지정하세요.";

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error(transparent)]
    Daemon(#[from] Error),
    #[error("Check the command with akaito --help. akaito --help로 명령어를 확인하세요.")]
    Usage,
    #[error("Invalid environment setting. 환경 변수 설정을 확인하세요.")]
    Setting,
    #[error(
        "Check the local JSON file in AKAITO_FAKE_SCRIPT. AKAITO_FAKE_SCRIPT에 지정한 로컬 JSON 파일을 확인하세요."
    )]
    Script,
    #[error(
        "Set AKAITO_CODEX_BIN to the absolute path of a trusted Codex executable. AKAITO_CODEX_BIN에 신뢰하는 Codex 실행 파일의 절대 경로를 지정하세요."
    )]
    Codex,
    #[error(
        "Set AKAITO_DAEMON_DIR to a private absolute path outside the checkout. AKAITO_DAEMON_DIR에 저장소 밖의 소유자 전용 절대 경로를 지정하세요."
    )]
    Directory,
    #[error(
        "Cannot prepare the local socket. Try a shorter AKAITO_DAEMON_DIR. 로컬 소켓을 준비할 수 없습니다. AKAITO_DAEMON_DIR에 더 짧은 경로를 지정하세요."
    )]
    SocketPath,
    #[error(
        "Pair this machine first with akaito pair --stdin. 먼저 akaito pair --stdin로 기기를 연결하세요."
    )]
    Unpaired,
    #[error(
        "Check the code and AKAITO_MACHINE_NAME. 연결 코드와 AKAITO_MACHINE_NAME을 확인하세요."
    )]
    InvalidPair,
    #[error("Request a new pairing code. 새 연결 코드를 발급받으세요.")]
    InvalidCode,
    #[error("The server rejected pairing. 서버에서 기기 연결을 거부했습니다.")]
    Rejected,
    #[error(
        "The server accepted the code, but saving the pairing failed. Check the machine list and revoke any unused pairing before retrying. 서버가 코드를 수락했지만 기기에 연결 정보를 저장하지 못했습니다. 다시 시도하기 전에 기기 목록에서 사용하지 않는 연결을 해제하세요."
    )]
    PairingNotSaved,
}

type Result<T> = std::result::Result<T, Failure>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if let Err(error) = execute().await {
        let _ = writeln!(io::stderr().lock(), "{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

// A closed status pipe must not turn a committed action into a failure.
fn print_status(message: &str) {
    let _ = writeln!(io::stdout().lock(), "{message}");
}

async fn execute() -> Result<()> {
    let args = env::args_os()
        .skip(1)
        .take(4)
        .map(|arg| arg.into_string().map_err(|_| Failure::Usage))
        .collect::<Result<Vec<_>>>()?;
    match args.as_slice() {
        [command] if command == "mcp" => mcp::relay_stdio().await?,
        [command] if command == "--help" => print_status(HELP),
        [command] if command == "--version" => {
            print_status(concat!("akaito ", env!("CARGO_PKG_VERSION")));
        }
        [command] if command == "run" => {
            let script = setting("AKAITO_FAKE_SCRIPT")?;
            let fake = fake::Config::load(script.as_deref().map(Path::new))
                .map_err(|_| Failure::Script)?;
            let mut config = Config::from(fake);
            if let Some(path) = setting("AKAITO_CODEX_BIN").map_err(|_| Failure::Codex)? {
                config = config.with_codex(path.into()).map_err(|_| Failure::Codex)?;
            }
            let store = open_store(false).await?;
            mcp::socket_path(store.dir()).map_err(|_| Failure::SocketPath)?;
            driver::run(store, config).await?;
        }
        [command, code] if command == "pair" && (code == "--stdin" || !code.starts_with('-')) => {
            let mut line = String::new();
            let code = if code == "--stdin" {
                // At most 64 Unicode scalars plus a possible CRLF. Never
                // trim or truncate a longer input into a different code.
                io::stdin()
                    .lock()
                    .take(64 * 4 + 3)
                    .read_line(&mut line)
                    .map_err(|_| Failure::InvalidPair)?;
                let code = line.strip_suffix('\n').unwrap_or(&line);
                code.strip_suffix('\r').unwrap_or(code)
            } else {
                code
            };
            pair(code).await?;
            print_status("Machine paired. 기기를 연결했습니다.");
        }
        [command, action, path] if command == "repo" && action == "add" && path == "." => {
            let store = open_store(true).await?;
            store.pairing().await?.ok_or(Failure::Unpaired)?;
            git::register(&store, Path::new(".")).await?;
            print_status("Repository registered locally. 이 기기에 저장소를 등록했습니다.");
        }
        _ => return Err(Failure::Usage),
    }
    Ok(())
}

fn setting(key: &str) -> Result<Option<String>> {
    match env::var(key) {
        Err(env::VarError::NotPresent) => Ok(None),
        Ok(value) if !value.trim().is_empty() && !value.contains(char::is_control) => {
            Ok(Some(value))
        }
        _ => Err(Failure::Setting),
    }
}

// Even an incomplete checkout rules out storage. An empty directory
// mounted read-only from a separate filesystem cannot hold Git metadata.
fn has_git_marker(dir: &Path) -> bool {
    use rustix::fs::{
        AtFlags, Dir, Mode, OFlags, StatVfsMountFlags, fstatvfs, lstat, open, statat,
    };

    // Never follow a .git symlink or open a linked checkout file. Only
    // absence permits storage without further checks.
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let fd = match open(dir.join(".git"), flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(error) => return error != rustix::io::Errno::NOENT,
    };
    // Look up "." to require search permission as well as read permission.
    // Use the same descriptor for the mount flags and every directory entry.
    let (Ok(parent), Ok(meta), Ok(mount)) = (
        lstat(dir),
        statat(&fd, ".", AtFlags::empty()),
        fstatvfs(&fd),
    ) else {
        return true;
    };
    if meta.st_dev == parent.st_dev
        || meta.st_mode & 0o222 != 0
        || !mount.f_flag.contains(StatVfsMountFlags::RDONLY)
    {
        return true;
    }
    let Ok(mut entries) = Dir::new(fd) else {
        return true;
    };
    entries
        .any(|entry| !entry.is_ok_and(|entry| matches!(entry.file_name().to_bytes(), b"." | b"..")))
}

async fn open_store(registering: bool) -> Result<Store> {
    let dir = if let Some(path) = setting("AKAITO_DAEMON_DIR")? {
        PathBuf::from(path)
    } else if let Some(path) = setting("XDG_DATA_HOME")? {
        PathBuf::from(path).join("akaito")
    } else {
        PathBuf::from(setting("HOME")?.ok_or(Failure::Directory)?).join(".local/share/akaito")
    };
    if !dir.is_absolute()
        || dir.parent().is_none()
        || dir
            .components()
            .any(|part| part == Component::ParentDir || part.as_os_str() == ".git")
    {
        return Err(Failure::Directory);
    }

    // Walk from the root without following symlinks. Check the existing
    // prefixes before Store can create even the first missing directory.
    let mut prefix = PathBuf::new();
    for part in dir.components() {
        prefix.push(part);
        match prefix.symlink_metadata() {
            Ok(meta) if meta.is_dir() && !has_git_marker(&prefix) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => break,
            _ => return Err(Failure::Directory),
        }
    }

    // Also forbid placing a checkout inside the daemon directory, even
    // if the proposed registration root has no valid Git marker yet.
    let cwd = env::current_dir().map_err(Error::from)?;
    if (dir.starts_with(&cwd) || cwd.starts_with(&dir)) && (registering || has_git_marker(&cwd)) {
        return Err(Failure::Directory);
    }
    Ok(Store::open(&dir).await?)
}

async fn pair(code: &str) -> Result<()> {
    let origin = setting("AKAITO_SERVER")?.unwrap_or_else(|| "http://localhost:3210".into());
    let origin = server_origin(&origin)?.origin().ascii_serialization();
    let request = Client::Pair {
        code: code.to_owned(),
        name: setting("AKAITO_MACHINE_NAME")?.unwrap_or_else(|| "Akaito".into()),
    };
    request.validate().map_err(|_| Failure::InvalidPair)?;

    let store = open_store(false).await?;
    // Keep the directory lock across redemption and persistence. A second
    // process must not consume a code for an already paired directory.
    let _lock = store.try_lock()?;
    if store.pairing().await?.is_some() {
        return Err(Error::AlreadyPaired.into());
    }
    mcp::socket_path(store.dir()).map_err(|_| Failure::SocketPath)?;
    let mut link = Link::connect(&origin).await?;
    match link.request(&request).await? {
        Server::Paired {
            workspace_id,
            daemon_id,
            token,
        } => store
            .save_pairing(&Pairing {
                origin,
                workspace_id,
                daemon_id,
                token,
            })
            .await
            .map_err(|_| Failure::PairingNotSaved),
        Server::Error {
            code: ErrorCode::Unauthorized,
        } => Err(Failure::InvalidCode),
        Server::Error { .. } => Err(Failure::Rejected),
        _ => Err(Error::LinkProtocol.into()),
    }
}
