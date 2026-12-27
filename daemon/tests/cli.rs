#![cfg(unix)]

use std::{
    ffi::OsStr,
    fs::{self, Permissions},
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    path::Path,
    process::Stdio,
    time::Duration,
};

use akaito_daemon::{Error, Pairing, Store, runtime::mcp};
use akaito_protocol::{Client, ErrorCode, Runtime, Secret, Server};
use futures_util::{SinkExt, StreamExt};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UnixListener},
    process::Command,
    time::timeout,
};
use tokio_tungstenite::{accept_async, tungstenite::Message};
use uuid::Uuid;

const CODE: &str = "D3MQ-AC7K";
const NAME: &str = "비공개 기기";
const TOKEN: Secret = Secret([145; 32]);
const LIMIT: Duration = Duration::from_secs(10);

fn fixture() -> TempDir {
    let dir = tempfile::Builder::new()
        .prefix("c")
        .rand_bytes(8)
        .tempdir()
        .unwrap();
    fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();
    dir
}

fn cli(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_akaito"));
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("RUST_LOG", "trace")
        .current_dir(dir)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    command
}

async fn check(command: &mut Command, success: bool, expected: &str) {
    let output = timeout(LIMIT, command.output()).await.unwrap().unwrap();
    assert_eq!(output.status.success(), success);
    let (message, silent) = if success {
        (output.stdout, output.stderr)
    } else {
        (output.stderr, output.stdout)
    };
    assert!(silent.is_empty());
    let text = String::from_utf8(message).unwrap();
    let cwd = command.as_std().get_current_dir().unwrap();
    assert!(!text.contains(cwd.to_str().unwrap()));
    for private in [
        CODE,
        NAME,
        "145,145",
        "145, 145",
        "SECRET",
        "test-results",
        "127.0.0.1",
        "주문 서비스",
    ] {
        assert!(!text.contains(private));
    }
    assert!(text.contains(expected));
    assert!(text.chars().any(|ch| ('가'..='힣').contains(&ch)));
    assert!(text.contains(|ch: char| ch.is_ascii_alphabetic()));
}

async fn check_closed_pipe(command: &mut Command, success: bool) {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    command.env("RUST_BACKTRACE", "1");
    if success {
        command.stdout(Stdio::from(writer)).stderr(Stdio::piped());
    } else {
        command.stderr(Stdio::from(writer)).stdout(Stdio::piped());
    }
    // Command::output would replace our closed pipe with a fresh one.
    let child = command.spawn().unwrap();
    let output = timeout(LIMIT, child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(if success { 0 } else { 1 }));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[tokio::test]
async fn closed_status_and_error_pipes_preserve_the_command_exit_code() {
    let temp = fixture();
    check_closed_pipe(cli(temp.path()).arg("--help"), true).await;
    check_closed_pipe(cli(temp.path()).arg("SECRET"), false).await;
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn help_and_bad_arguments_never_need_configuration_or_echo_input() {
    let temp = fixture();
    let cli = || cli(temp.path());
    check(cli().arg("--help"), true, "akaito repo add .").await;
    check(cli().arg("--help"), true, "AKAITO_CODEX_BIN").await;
    let version = cli().arg("--version").output().await.unwrap();
    assert!(version.status.success() && version.stderr.is_empty());
    assert_eq!(
        version.stdout,
        concat!("akaito ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
    for args in [
        &[][..],
        &["pair"],
        &["pair", CODE, "SECRET"],
        &["mcp", CODE],
        &["--version", "SECRET"],
        &["run", "SECRET"],
        &["repo", "add", "SECRET"],
        &["repo", "add", ".", CODE],
    ] {
        check(cli().args(args), false, "akaito --help").await;
    }
    check(
        cli().arg("pair").arg(OsStr::from_bytes(b"SECRET\xff")),
        false,
        "akaito --help",
    )
    .await;
    check(cli().args(["pair", CODE]), false, "AKAITO_DAEMON_DIR").await;
    check(cli().arg("run"), false, "AKAITO_DAEMON_DIR").await;
    check(cli().arg("mcp"), false, "Invalid data").await;
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn invalid_settings_never_fall_back_and_bad_pair_inputs_stay_local() {
    let temp = fixture();
    let dir = temp.path();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let command = || {
        let mut cmd = cli(dir);
        cmd.env("HOME", dir)
            .env("AKAITO_SERVER", &origin)
            .arg("pair");
        cmd
    };
    for key in [
        "AKAITO_SERVER",
        "AKAITO_MACHINE_NAME",
        "AKAITO_DAEMON_DIR",
        "XDG_DATA_HOME",
        "HOME",
    ] {
        for value in [OsStr::from_bytes(b"SECRET\xff"), OsStr::new("")] {
            check(command().arg(CODE).env(key, value), false, "environment").await;
        }
    }
    for key in ["AKAITO_DAEMON_DIR", "XDG_DATA_HOME", "HOME"] {
        check(command().arg(CODE).env(key, "SECRET"), false, "absolute").await;
    }
    check(
        command()
            .arg(CODE)
            .env("AKAITO_SERVER", format!("{origin}/?SECRET")),
        false,
        "HTTPS",
    )
    .await;
    check(
        command()
            .arg(CODE)
            .env("AKAITO_MACHINE_NAME", "a".repeat(121)),
        false,
        "AKAITO_MACHINE_NAME",
    )
    .await;
    check(command().arg("a".repeat(65)), false, "AKAITO_MACHINE_NAME").await;
    assert_eq!(dir.read_dir().unwrap().count(), 0);
    assert!(
        timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn pair_persists_only_a_successful_exchange_and_guards_redemption_with_the_lock() {
    let temp = fixture();
    let dir = temp.path();
    let data = dir.join("data");
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let pair = || {
        let mut cmd = cli(dir);
        cmd.env("AKAITO_DAEMON_DIR", &data)
            .env("AKAITO_SERVER", &origin)
            .args(["pair", CODE]);
        cmd
    };
    check(
        pair().env("AKAITO_DAEMON_DIR", dir.join("a".repeat(128))),
        false,
        "shorter",
    )
    .await;
    let expected = Pairing {
        origin: origin.clone(),
        workspace_id: Uuid::new_v4(),
        daemon_id: Uuid::new_v4(),
        token: TOKEN,
    };
    let cases = [
        (
            "Akaito",
            Server::Error {
                code: ErrorCode::Unauthorized,
            }
            .encode()
            .unwrap(),
            "new pairing code",
        ),
        (
            "Akaito",
            Server::Error {
                code: ErrorCode::Busy,
            }
            .encode()
            .unwrap(),
            "rejected pairing",
        ),
        ("Akaito", "SECRET".to_owned(), "Unexpected server reply"),
        (
            NAME,
            Server::Paired {
                workspace_id: expected.workspace_id,
                daemon_id: expected.daemon_id,
                token: TOKEN,
            }
            .encode()
            .unwrap(),
            "Machine paired",
        ),
    ];
    for (name, reply, message) in cases {
        let success = name == NAME;
        let mut command = pair();
        if success {
            command.env("AKAITO_MACHINE_NAME", name);
        }
        let peer = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let Some(Ok(Message::Text(text))) = ws.next().await else {
                panic!("expected pair")
            };
            let request = Client::decode(&text).unwrap();
            assert!(
                request
                    == Client::Pair {
                        code: CODE.into(),
                        name: name.into()
                    }
            );
            if success {
                // The first pair has sent the code but has not saved the token yet.
                check(&mut pair(), false, &Error::Locked.to_string()).await;
            }
            ws.send(Message::text(reply)).await.unwrap();
        };
        timeout(LIMIT, async {
            tokio::join!(peer, check(&mut command, success, message));
        })
        .await
        .unwrap();
        let store = Store::open(&data).await.unwrap();
        assert!(store.pairing().await.unwrap().as_ref() == success.then_some(&expected));
        store.pool().close().await;
    }
    check(&mut pair(), false, &Error::AlreadyPaired.to_string()).await;
    assert!(
        timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
    let store = Store::open(&data).await.unwrap();
    assert!(store.pairing().await.unwrap() == Some(expected));
}

#[tokio::test]
async fn after_redemption_the_exit_code_depends_on_storage_and_not_the_status_pipe() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    for (code, fail_save) in [(CODE, true), ("X5VN-MG78", false)] {
        let temp = fixture();
        let dir = temp.path();
        let data = dir.join("d");
        let store = Store::open(&data).await.unwrap();
        if fail_save {
            sqlx::query(
                "CREATE TRIGGER reject_pair BEFORE INSERT ON machine
                 BEGIN SELECT RAISE(ABORT, 'SECRET'); END",
            )
            .execute(store.pool())
            .await
            .unwrap();
        }
        let peer = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let Some(Ok(Message::Text(text))) = ws.next().await else {
                panic!("expected pair")
            };
            assert!(
                matches!(Client::decode(&text).unwrap(), Client::Pair { code: sent, .. } if sent == code)
            );
            let reply = Server::Paired {
                workspace_id: Uuid::new_v4(),
                daemon_id: Uuid::new_v4(),
                token: TOKEN,
            };
            ws.send(Message::text(reply.encode().unwrap()))
                .await
                .unwrap();
        };
        let client = async {
            let mut command = cli(dir);
            command
                .args(["pair", code])
                .env(
                    "AKAITO_SERVER",
                    format!("http://{}", listener.local_addr().unwrap()),
                )
                .env("AKAITO_DAEMON_DIR", &data);
            if fail_save {
                check(
                    &mut command,
                    false,
                    "Check the machine list and revoke any unused pairing before retrying.",
                )
                .await;
            } else {
                check_closed_pipe(&mut command, true).await;
            }
        };
        timeout(LIMIT, async {
            tokio::join!(peer, client);
        })
        .await
        .unwrap();
        assert_eq!(store.pairing().await.unwrap().is_none(), fail_save);
        store.pool().close().await;
    }
}

async fn git(root: &Path, args: &[&str]) {
    let result = Command::new("/usr/bin/git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "")
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .output()
        .await
        .unwrap();
    assert!(result.status.success());
}

#[tokio::test]
async fn add_requires_a_pairing_and_registers_once_while_the_daemon_is_locked() {
    let temp = fixture();
    let dir = temp.path();
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("test-results");
    fs::create_dir_all(&base).unwrap();
    let checkout = tempfile::tempdir_in(base).unwrap();
    let repo = checkout.path().join("주문 서비스");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "--initial-branch=main"]).await;
    git(&repo, &["commit", "--allow-empty", "-qm", "base"]).await;
    fs::write(repo.join("dirty"), "keep me").unwrap();
    let add = || {
        let mut cmd = cli(&repo);
        cmd.env("HOME", dir).args(["repo", "add", "."]);
        cmd
    };
    check(&mut add(), false, "akaito pair --stdin").await;
    assert!(dir.join(".local/share/akaito/daemon.db").is_file());
    check(
        add().env("XDG_DATA_HOME", dir),
        false,
        "akaito pair --stdin",
    )
    .await;
    let data = dir.join("akaito");
    assert!(data.join("daemon.db").is_file());
    let store = Store::open(&data).await.unwrap();
    store
        .save_pairing(&Pairing {
            origin: "https://akaito.example".into(),
            workspace_id: Uuid::new_v4(),
            daemon_id: Uuid::new_v4(),
            token: TOKEN,
        })
        .await
        .unwrap();
    let _lock = store.try_lock().unwrap();
    let subdir = repo.join("SECRET");
    fs::create_dir(&subdir).unwrap();
    check(
        add().current_dir(&subdir).env("AKAITO_DAEMON_DIR", &data),
        false,
        &Error::Repository.to_string(),
    )
    .await;
    check_closed_pipe(add().env("AKAITO_DAEMON_DIR", &data), true).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM repository")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(count, 1);
    for _ in 0..2 {
        check(
            add()
                .env("AKAITO_DAEMON_DIR", &data)
                .env("AKAITO_SERVER", "SECRET"),
            true,
            "registered locally",
        )
        .await;
    }
    let registered: Vec<(String, String, String)> =
        sqlx::query_as("SELECT name,default_branch,root FROM repository")
            .fetch_all(store.pool())
            .await
            .unwrap();
    assert_eq!(
        registered,
        vec![(
            "주문 서비스".into(),
            "main".into(),
            repo.to_str().unwrap().into()
        )]
    );
    assert_eq!(fs::read(repo.join("dirty")).unwrap(), b"keep me");
}

#[tokio::test]
async fn unsafe_storage_never_creates_files_or_redeems_a_code_from_any_cwd() {
    let temp = fixture();
    let root = temp.path();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());

    for path in ["primary/.git", "primary/a/b", "other"] {
        fs::create_dir_all(root.join(path)).unwrap();
    }
    symlink("primary", root.join("alias")).unwrap();

    for args in [&["repo", "add", "."][..], &["pair", CODE], &["run"]] {
        for (cwd, path) in [
            ("primary", "alias/SECRET"),
            ("other", "alias/"),
            ("other", "other/../SECRET"),
            ("other", "new/.git/SECRET"),
        ] {
            let data = root.join(path);
            let existed = data.exists();
            check(
                cli(&root.join(cwd))
                    .args(args)
                    .env("AKAITO_SERVER", &origin)
                    .env("AKAITO_DAEMON_DIR", &data),
                false,
                "private absolute",
            )
            .await;
            assert_eq!(data.exists(), existed);
            assert!(!data.join("daemon.db").exists());
        }
        for key in ["HOME", "XDG_DATA_HOME"] {
            check(
                cli(&root.join("other"))
                    .args(args)
                    .env("AKAITO_SERVER", &origin)
                    .env(key, root.join("alias")),
                false,
                "private absolute",
            )
            .await;
        }
    }
    // The daemon directory may not overlap the repository being registered.
    for (cwd, path) in [("alias", "primary/SECRET"), ("primary/a/b", "primary/a")] {
        check(
            cli(&root.join(cwd))
                .args(["repo", "add", "."])
                .env("AKAITO_DAEMON_DIR", root.join(path)),
            false,
            "private absolute",
        )
        .await;
    }
    for path in ["primary/SECRET", "primary/.local", "primary/akaito", "new"] {
        assert!(!root.join(path).exists());
    }
    assert!(
        timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn storage_inside_a_checkout_only_warns_and_git_leftovers_are_ignored() {
    let temp = fixture();
    let root = temp.path();
    for path in ["main/.git", "leftover/.git/worktrees", "linked", "other"] {
        fs::create_dir_all(root.join(path)).unwrap();
    }
    fs::write(root.join("main/.git/HEAD"), b"ref: refs/heads/main\n").unwrap();
    fs::write(root.join("linked/.git"), b"gitdir: ../main/.git\n").unwrap();
    for (parent, warns) in [("main", true), ("linked", true), ("leftover", false)] {
        let data = root.join(parent).join("SECRET/data");
        // Registration opens storage, then stops because nothing is paired.
        let mut add = cli(&root.join("other"));
        add.args(["repo", "add", "."])
            .env("AKAITO_DAEMON_DIR", &data);
        check(&mut add, false, "akaito pair --stdin").await;
        let stderr = String::from_utf8(add.output().await.unwrap().stderr).unwrap();
        assert_eq!(stderr.matches("Warning:").count(), usize::from(warns));
        assert!(data.join("daemon.db").is_file());
    }
}

#[tokio::test]
async fn service_install_writes_and_starts_a_paired_user_service() {
    let temp = fixture();
    let dir = temp.path();
    let (bin, data) = (dir.join("50%"), dir.join("data"));
    fs::create_dir(&bin).unwrap();
    // Stand in for systemctl so that tests never touch the real session.
    let fake = |active: u8| {
        let file = bin.join("systemctl");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{}/log'\n[ \"$2\" != is-active ] || exit {active}\n",
            dir.display()
        );
        fs::write(&file, script).unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o700)).unwrap();
    };
    fake(0);
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let install = || {
        let mut command = cli(dir);
        command
            .args(["service", "install"])
            .env("HOME", dir)
            .env("PATH", &path)
            .env("AKAITO_DAEMON_DIR", &data);
        command
    };
    let unit = dir.join(".config/systemd/user/akaito.service");
    check(install().env("PATH", dir), false, "akaito run").await;
    check(&mut install(), false, "akaito pair --stdin").await;
    let store = Store::open(&data).await.unwrap();
    store
        .save_pairing(&Pairing {
            origin: "https://akaito.example".into(),
            workspace_id: Uuid::new_v4(),
            daemon_id: Uuid::new_v4(),
            token: TOKEN,
        })
        .await
        .unwrap();
    check(
        install().env("AKAITO_CODEX_BIN", "relative"),
        false,
        "AKAITO_CODEX_BIN",
    )
    .await;
    // A daemon in a terminal holds the lock while the service is inactive.
    fake(3);
    let lock = store.try_lock().unwrap();
    check(&mut install(), false, "outside the service").await;
    drop(lock);
    assert!(!unit.exists());
    check(&mut install(), false, "journalctl").await;

    fake(0);
    fs::write(dir.join("log"), "").unwrap();
    check(&mut install(), true, "Simulation only").await;
    assert!(!fs::read_to_string(&unit).unwrap().contains("CODEX"));
    assert_eq!(
        fs::read_to_string(dir.join("log")).unwrap(),
        "--user show-environment\n--user is-active --quiet akaito\n--user daemon-reload\n\
         --user enable akaito\n--user restart akaito\n--user is-active --quiet akaito\n"
    );
    let codex = bin.join("systemctl");
    check(
        install().env("AKAITO_CODEX_BIN", &codex),
        true,
        "Codex is enabled",
    )
    .await;
    let text = fs::read_to_string(&unit).unwrap();
    let escaped = |path: &str| path.replace('%', "%%");
    for line in [
        format!("ExecStart=\"{}\" run", env!("CARGO_BIN_EXE_akaito")),
        format!("Environment=\"AKAITO_DAEMON_DIR={}\"", data.display()),
        format!(
            "Environment=\"AKAITO_CODEX_BIN={}\"",
            escaped(codex.to_str().unwrap())
        ),
        format!("Environment=\"PATH={}\"", escaped(&path)),
    ] {
        assert!(text.lines().any(|found| found == line), "{line}");
    }
}

#[tokio::test]
async fn run_rejects_invalid_script_settings_before_opening_storage() {
    let temp = fixture();
    let dir = temp.path();
    let data = dir.join("state");
    fs::write(dir.join("SECRET.json"), br#"{"SECRET":"bad script"}"#).unwrap();
    let run = || {
        let mut command = cli(dir);
        command.arg("run").env("AKAITO_DAEMON_DIR", &data);
        command
    };
    for value in [
        OsStr::from_bytes(b"SECRET\xff"),
        OsStr::new(""),
        OsStr::new("  "),
    ] {
        check(run().env("AKAITO_FAKE_SCRIPT", value), false, "environment").await;
    }
    for file in ["SECRET.json", "SECRET-missing", "."] {
        check(
            run().env("AKAITO_FAKE_SCRIPT", file),
            false,
            "AKAITO_FAKE_SCRIPT",
        )
        .await;
    }
    assert!(!data.exists());
}

#[tokio::test]
async fn run_requires_an_absolute_executable_before_enabling_codex_or_opening_storage() {
    let temp = fixture();
    let dir = temp.path();
    let data = dir.join("data");
    let script = dir.join("SECRET");
    let missing = dir.join("missing");
    let dangling = dir.join("dangling");
    fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&script, Permissions::from_mode(0o600)).unwrap();
    symlink(&missing, &dangling).unwrap();
    symlink(env!("CARGO_BIN_EXE_akaito"), dir.join("relative")).unwrap();
    for value in [
        OsStr::from_bytes(b"SECRET\xff"),
        OsStr::new(""),
        OsStr::new(" "),
        OsStr::new("relative"),
        OsStr::new("./relative"),
        OsStr::new("/bin/sh\n"),
        dir.as_os_str(),
        script.as_os_str(),
        missing.as_os_str(),
        dangling.as_os_str(),
    ] {
        check(
            cli(dir)
                .arg("run")
                .env("AKAITO_DAEMON_DIR", &data)
                .env("AKAITO_CODEX_BIN", value),
            false,
            "AKAITO_CODEX_BIN",
        )
        .await;
        assert!(!data.exists());
    }
}

#[tokio::test]
async fn run_holds_ownership_through_sync_and_exits_on_revocation_or_rejection() {
    let temp = fixture();
    let dir = temp.path();
    let data = dir.join("d");
    let run = || {
        let mut command = cli(dir);
        command
            .arg("run")
            .env("AKAITO_DAEMON_DIR", &data)
            .env("AKAITO_SERVER", "SECRET"); // Only the paired origin may receive login.
        command
    };
    check(
        run().env("AKAITO_DAEMON_DIR", dir.join("a".repeat(128))),
        false,
        "shorter",
    )
    .await;
    check(&mut run(), false, &Error::NotPaired.to_string()).await;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let store = Store::open(&data).await.unwrap();
    let pairing = Pairing {
        origin: format!("http://{}", listener.local_addr().unwrap()),
        workspace_id: Uuid::new_v4(),
        daemon_id: Uuid::new_v4(),
        token: TOKEN,
    };
    store.save_pairing(&pairing).await.unwrap();
    let login = Client::Login {
        token: TOKEN,
        runtimes: vec![Runtime::Fake],
    };
    let accepted = [
        (
            login.clone(),
            Server::Welcome {
                workspace_id: pairing.workspace_id,
                daemon_id: pairing.daemon_id,
            },
        ),
        (
            Client::Sync {
                local: vec![],
                after: None,
            },
            Server::Synced {
                runs: vec![],
                next: None,
            },
        ),
        (
            Client::Poll {
                can_start: true,
                can_steer: vec![],
            },
            Server::Error {
                code: ErrorCode::Revoked,
            },
        ),
    ];
    let rejected = [(
        login,
        Server::Error {
            code: ErrorCode::Unauthorized,
        },
    )];
    fs::write(dir.join("SECRET.json"), br#"{"cancel_delay_ms":10}"#).unwrap();
    for (steps, error) in [
        (&accepted[..], Error::Revoked),
        (&rejected[..], Error::CredentialRejected),
    ] {
        let mut command = run();
        if error == Error::CredentialRejected {
            command.env("AKAITO_FAKE_SCRIPT", "SECRET.json");
        }
        let peer = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            for (expected, reply) in steps {
                let Some(Ok(Message::Text(text))) = ws.next().await else {
                    panic!("missing daemon request")
                };
                assert!(Client::decode(&text).unwrap() == *expected);
                assert!(matches!(store.try_lock(), Err(Error::Locked)));
                ws.send(Message::text(reply.encode().unwrap()))
                    .await
                    .unwrap();
            }
        };
        let message = error.to_string();
        timeout(LIMIT, async {
            tokio::join!(peer, check(&mut command, false, &message));
        })
        .await
        .unwrap();
        store.try_lock().unwrap().unlock().unwrap();
        assert!(store.pairing().await.unwrap().as_ref() == Some(&pairing));
    }
}

#[tokio::test]
async fn mcp_uses_only_the_relay_socket_and_keeps_stdout_clean() {
    let temp = fixture();
    let dir = temp.path();
    let socket = dir.join("SECRET");
    let listener = UnixListener::bind(&socket).unwrap();
    fs::set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
    let capability = "ab".repeat(32);
    let mut child = cli(dir)
        .arg("mcp")
        .env(mcp::SOCKET_ENV, &socket)
        .env(mcp::SECRET_ENV, &capability)
        .env("AKAITO_DAEMON_DIR", dir.join("unexpected"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    timeout(LIMIT, async {
        let mut stdin = child.stdin.take().unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut bytes = [0; 64];
        peer.read_exact(&mut bytes).await.unwrap();
        assert!(bytes == capability.as_bytes());
        peer.write_u8(1).await.unwrap();
        stdin.write_all(b"request\n").await.unwrap();
        peer.read_exact(&mut bytes[..8]).await.unwrap();
        assert_eq!(&bytes[..8], b"request\n");
        peer.write_all(b"response\n").await.unwrap();
        drop(peer);
        let output = child.wait_with_output().await.unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout, b"response\n");
    })
    .await
    .unwrap();
    assert!(!dir.join("unexpected").exists());
}

#[tokio::test]
async fn pairing_reads_a_bounded_line_without_the_code_in_argv_or_diagnostics() {
    let temp = fixture();
    let data = temp.path().join("data");
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    for (code, valid) in [
        (CODE.to_owned(), true),
        (String::new(), false),
        ("x".repeat(300), false),
    ] {
        let data = data.with_extension(code.len().to_string());
        let mut child = cli(temp.path())
            .args(["pair", "--stdin"])
            .env("AKAITO_DAEMON_DIR", &data)
            .env(
                "AKAITO_SERVER",
                format!("http://{}", listener.local_addr().unwrap()),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{code}\r\n").as_bytes())
            .await
            .unwrap();
        if valid {
            let peer = async {
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = accept_async(stream).await.unwrap();
                let Some(Ok(Message::Text(text))) = ws.next().await else {
                    panic!("missing pair request")
                };
                assert!(
                    matches!(Client::decode(&text).unwrap(),Client::Pair{code,..} if code==CODE)
                );
                let paired = Server::Paired {
                    workspace_id: Uuid::new_v4(),
                    daemon_id: Uuid::new_v4(),
                    token: TOKEN,
                };
                ws.send(Message::text(paired.encode().unwrap()))
                    .await
                    .unwrap();
            };
            tokio::select! {
                _ = child.wait() => panic!("pair --stdin exited without sending a valid code"),
                result = timeout(LIMIT,peer) => result.unwrap(),
            }
        }
        let output = timeout(LIMIT, child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(output.status.success(), valid);
        assert!(!String::from_utf8_lossy(&output.stdout).contains(CODE));
        assert!(!String::from_utf8_lossy(&output.stderr).contains(CODE));
        if !valid {
            assert!(String::from_utf8_lossy(&output.stderr).contains("Check the code"));
            assert!(!data.exists());
        }
    }
}
