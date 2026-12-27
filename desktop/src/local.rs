//! The installed daemon is a separate, owner-selected executable.
//! Never accept a source, checkout or command line from a server response.
use std::{
    env,
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
        if !home.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let directory = home.join(".local/bin");
        let mut cmd = Command::new(directory.join("akaito"));
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match self {
            Self::Install(path) => return install(Path::new(&path), &directory),
            Self::Pair { server, code } => {
                cmd.env("AKAITO_SERVER", server).args(["pair", &code]);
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
                thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
        }
        if !cmd.status()?.success() {
            return Err(io::ErrorKind::Other.into());
        }
        Ok(())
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
