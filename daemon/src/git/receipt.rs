//! Receipts stay outside the writable worktrees and never contain credentials
//! or local paths. Missing or altered receipts cannot be recreated on reuse.

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::{
    fs::{DirBuilder, File, OpenOptions, TryLockError},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::repository::{check_dir, path_str};
use crate::{Error, Result};

pub(super) fn directory(data: &Path, name: &str, create: bool) -> Result<PathBuf> {
    check_dir(data)?;
    let path = data.join(name);
    path_str(&path)?;
    if create {
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        match builder.create(&path) {
            Ok(()) => File::open(data)?.sync_all()?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
    }
    let dir = check_dir(&path)?;
    #[cfg(unix)]
    if dir.uid() != rustix::process::geteuid().as_raw() || dir.mode() & 0o7777 != 0o700 {
        return Err(Error::UnsafeStorage);
    }
    Ok(path)
}

pub(super) async fn lock_registrations(dir: &Path) -> Result<File> {
    let file = File::open(dir)?;
    timeout(Duration::from_secs(5), async {
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) => sleep(Duration::from_millis(10)).await,
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    })
    .await
    .map_err(|_| Error::Storage)?
}

pub(super) fn identities(paths: &[&Path]) -> Result<String> {
    let mut proof = String::new();
    for path in paths {
        let meta = check_dir(path)?;
        #[cfg(unix)]
        proof.push_str(&format!("{} {}\n", meta.dev(), meta.ino()));
    }
    Ok(proof)
}

pub(super) enum Mode {
    Create,
    ResumePin,
    Verify,
}

pub(super) fn open(parent: &Path, id: &str, mode: Mode) -> Result<File> {
    let path = parent.join(format!("{id}.receipt"));
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        options
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let receipt = options
        .read(true)
        .write(!matches!(mode, Mode::Verify))
        .create_new(matches!(mode, Mode::Create))
        .create(matches!(mode, Mode::ResumePin))
        .open(path)?;
    let meta = receipt.metadata()?;
    if !meta.is_file() {
        return Err(Error::UnsafeStorage);
    }
    #[cfg(unix)]
    if meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7777 != 0o600
    {
        return Err(Error::UnsafeStorage);
    }
    Ok(receipt)
}

pub(super) fn confirm(file: &mut File, dir: &Path, proof: &str, fresh: bool) -> Result<()> {
    if fresh {
        file.write_all(proof.as_bytes())?;
        file.sync_all()?;
        File::open(dir)?.sync_all()?;
    } else {
        let mut saved = String::new();
        file.take(1024).read_to_string(&mut saved)?;
        if saved != proof {
            return Err(Error::Repository);
        }
    }
    Ok(())
}

pub(super) fn verify_registration(dir: &Path, id: Uuid, proof: &str) -> Result<()> {
    let mut file = open(dir, &id.to_string(), Mode::Verify).map_err(|_| Error::Repository)?;
    confirm(&mut file, dir, proof, false).map_err(|_| Error::Repository)
}
