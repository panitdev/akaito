use std::{
    env,
    io::{self, BufRead, ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Duration,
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
  akaito service install
                     Keep the daemon running in the background (Linux, systemd).
                     데몬을 백그라운드 서비스로 등록하고 시작합니다(Linux, systemd).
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

const CHECKOUT_WARNING: &str = "Warning: the daemon directory is inside a Git repository. It holds this machine's credential, so never commit it. 경고: 데몬 디렉터리가 Git 저장소 안에 있습니다. 이 기기의 인증 정보가 들어 있으므로 커밋하지 마세요.";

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
    #[error(
        "This needs Linux with a systemd user session. Otherwise keep akaito run open in a terminal. systemd 사용자 세션이 있는 Linux에서만 사용할 수 있습니다. 다른 환경에서는 터미널에서 akaito run을 계속 실행해 두세요."
    )]
    NoSystemd,
    #[error(
        "The daemon is already running outside the service. Stop it, then try again. 데몬이 서비스 밖에서 이미 실행 중입니다. 종료한 후 다시 시도하세요."
    )]
    AlreadyRunning,
    #[error(
        "The service did not stay running. Check journalctl --user -u akaito. 서비스가 계속 실행되지 않습니다. journalctl --user -u akaito에서 원인을 확인하세요."
    )]
    Service,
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
        [command, action] if command == "service" && action == "install" => {
            install_service().await?;
        }
        _ => return Err(Failure::Usage),
    }
    Ok(())
}

fn systemctl(args: &[&str]) -> bool {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

// Quote one word for a unit file, where % starts a specifier.
fn quoted(value: &str) -> String {
    let value = value.replace('\\', r"\\").replace('"', "\\\"");
    format!("\"{}\"", value.replace('%', "%%"))
}

async fn install_service() -> Result<()> {
    let codex = setting("AKAITO_CODEX_BIN").map_err(|_| Failure::Codex)?;
    if let Some(path) = &codex {
        let fake = fake::Config::load(None).map_err(|_| Failure::Script)?;
        Config::from(fake)
            .with_codex(path.into())
            .map_err(|_| Failure::Codex)?;
    }
    if !systemctl(&["show-environment"]) {
        return Err(Failure::NoSystemd);
    }
    let store = open_store(false).await?;
    store.pairing().await?.ok_or(Failure::Unpaired)?;
    // The service holds this lock itself while it is running.
    if !systemctl(&["is-active", "--quiet", "akaito"]) && store.try_lock().is_err() {
        return Err(Failure::AlreadyRunning);
    }

    let program = env::current_exe().map_err(Error::from)?;
    let program = program.to_str().ok_or(Failure::Setting)?;
    let mut unit = String::from(
        "[Unit]\nDescription=Akaito daemon\nStartLimitIntervalSec=300\nStartLimitBurst=5\n\n[Service]\n",
    );
    unit += &format!("ExecStart={} run\n", quoted(program));
    // Services do not inherit the shell's settings. Agents need its PATH.
    let dir = store.dir().to_str().ok_or(Failure::Directory)?.to_owned();
    for (key, value) in [
        ("AKAITO_DAEMON_DIR", Some(dir)),
        ("AKAITO_CODEX_BIN", codex.clone()),
        ("PATH", setting("PATH")?),
        ("CODEX_HOME", setting("CODEX_HOME")?),
    ] {
        if let Some(value) = value {
            unit += &format!("Environment={}\n", quoted(&format!("{key}={value}")));
        }
    }
    unit += "Restart=on-failure\nRestartSec=10\n\n[Install]\nWantedBy=default.target\n";
    drop(store);

    let config = match setting("XDG_CONFIG_HOME")? {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(setting("HOME")?.ok_or(Failure::Directory)?).join(".config"),
    };
    let units = config.join("systemd/user");
    std::fs::create_dir_all(&units).map_err(Error::from)?;
    std::fs::write(units.join("akaito.service"), unit).map_err(Error::from)?;
    let started = systemctl(&["daemon-reload"])
        && systemctl(&["enable", "akaito"])
        && systemctl(&["restart", "akaito"]);
    // systemd reports success before the daemon has checked its settings.
    tokio::time::sleep(Duration::from_secs(1)).await;
    if !started || !systemctl(&["is-active", "--quiet", "akaito"]) {
        return Err(Failure::Service);
    }
    print_status(
        "The daemon is running and will start when you log in. 데몬을 시작했습니다. 로그인할 때마다 자동으로 시작됩니다.",
    );
    print_status(if codex.is_some() {
        "Codex is enabled. Codex를 사용할 수 있습니다."
    } else {
        "Simulation only. To use Codex, set AKAITO_CODEX_BIN and run this again. 모의 실행만 가능합니다. Codex를 사용하려면 AKAITO_CODEX_BIN을 설정하고 다시 실행하세요."
    });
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

// Git ignores a .git directory without HEAD, so leftovers do not count.
fn is_checkout(dir: &Path) -> bool {
    let git = dir.join(".git");
    git.is_file() || git.join("HEAD").exists()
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
    let mut in_checkout = false;
    for part in dir.components() {
        prefix.push(part);
        match prefix.symlink_metadata() {
            Ok(meta) if meta.is_dir() => in_checkout |= is_checkout(&prefix),
            Err(e) if e.kind() == ErrorKind::NotFound => break,
            _ => return Err(Failure::Directory),
        }
    }

    // A registered repository and the daemon directory must not overlap.
    if registering {
        let cwd = env::current_dir().map_err(Error::from)?;
        if dir.starts_with(&cwd) || cwd.starts_with(&dir) {
            return Err(Failure::Directory);
        }
    }
    if in_checkout {
        let _ = writeln!(io::stderr().lock(), "{CHECKOUT_WARNING}");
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
