//! The installed daemon is a separate, owner-selected executable.
//! Never accept a source, checkout or command line from a server response.
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use uuid::Uuid;

fn install(source: &Path, directory: &Path) -> io::Result<()> {
    if !source.is_absolute() || !source.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut file = File::open(source)?;
    fs::create_dir_all(directory)?;
    let temp = directory.join(format!(".akaito-{}", Uuid::new_v4()));
    let mut dest = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        io::copy(&mut file, &mut dest)?;
        dest.sync_all()?;
        dest.set_permissions(fs::Permissions::from_mode(0o700))?;
        drop(dest);
        // Publish a complete executable, never silently replace an existing one.
        fs::hard_link(&temp, directory.join("akaito"))
    })();
    fs::remove_file(&temp)?;
    result
}

pub enum Operation {
    Install(String),
    Pair { server: String, code: String },
    Register(String),
    Start,
}
impl Operation {
    pub fn run(self) -> io::Result<()> {
        let home = PathBuf::from(env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?);
        if let Some(mut daemon) = self.launch(&home, None)? {
            thread::spawn(move || {
                let _ = daemon.wait();
            });
        }
        Ok(())
    }

    /// The caller owns the child for a start. Pass a private state directory
    /// to exercise the CLI in an isolated simulation with no agent runtime.
    pub fn launch(self, home: &Path, simulation: Option<&Path>) -> io::Result<Option<Child>> {
        if !home.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let directory = home.join(".local/bin");
        let mut cmd = Command::new(directory.join("akaito"));
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(dir) = simulation {
            cmd.env("HOME", home)
                .env("AKAITO_DAEMON_DIR", dir)
                .env_remove("AKAITO_CODEX_BIN")
                .env_remove("AKAITO_FAKE_SCRIPT");
        }
        match self {
            Self::Install(path) => return install(Path::new(&path), &directory).map(|_| None),
            Self::Pair { server, code } => {
                if code.contains(['\r', '\n']) || code.chars().count() > 64 {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                let mut child = cmd
                    .env("AKAITO_SERVER", server)
                    .args(["pair", "--stdin"])
                    .stdin(Stdio::piped())
                    .spawn()?;
                // Close the pipe before waiting, and reap the child on a broken pipe too.
                let write = child.stdin.take().unwrap().write_all(code.as_bytes());
                let status = child.wait()?;
                write?;
                if !status.success() {
                    return Err(io::ErrorKind::Other.into());
                }
                return Ok(None);
            }
            Self::Register(path) => {
                if !Path::new(&path).is_absolute() {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                cmd.current_dir(path).args(["repo", "add", "."]);
            }
            Self::Start => {
                let mut child = cmd.arg("run").spawn()?;
                thread::sleep(Duration::from_millis(400));
                if child.try_wait()?.is_some() {
                    return Err(io::ErrorKind::Other.into());
                }
                return Ok(Some(child));
            }
        }
        if !cmd.status()?.success() {
            return Err(io::ErrorKind::Other.into());
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installation_is_private_local_and_never_replaces_a_file() {
        let dir = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let source = dir.join("trusted");
        fs::write(&source, "first").unwrap();
        assert!(install(Path::new("relative"), &dir).is_err());
        install(&source, &dir).unwrap();
        let file = dir.join("akaito");
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        fs::write(&source, "second").unwrap();
        assert_eq!(
            install(&source, &dir).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "first");
        fs::remove_dir_all(&dir).unwrap();
    }
}
