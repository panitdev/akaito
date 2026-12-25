use std::{
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    time::Duration,
};

use akaito_protocol::Secret;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};
use url::{Host, Url};
use uuid::Uuid;

use crate::{Error, Result};

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    pool: SqlitePool,
}

// The token must never appear in diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    pub origin: String,
    pub workspace_id: Uuid,
    pub daemon_id: Uuid,
    pub token: Secret,
}

pub fn server_origin(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| Error::InvalidOrigin)?;
    let local = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || value.strip_suffix('/').unwrap_or(value) != url.origin().ascii_serialization()
    {
        return Err(Error::InvalidOrigin);
    }
    Ok(url)
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self> {
        let dir = private_directory(path)?;
        let db = dir.join("daemon.db");
        let options = SqliteConnectOptions::new()
            .filename(db)
            .foreign_keys(true)
            .pragma("recursive_triggers", "ON")
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full);
        // Two fresh connections can both hold a read lock while switching to
        // WAL. SQLite returns SQLITE_BUSY immediately to break that deadlock.
        let mut delay_ms = 10;
        let pool = loop {
            match SqlitePool::connect_with(options.clone()).await {
                Err(sqlx::Error::Database(error))
                    if error.code().as_deref() == Some("5") && delay_ms <= 160 =>
                {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    delay_ms *= 2;
                }
                result => break result?,
            }
        };
        // SQLx's SQLite migrator has no advisory lock. Serialize a simultaneous
        // first open by two local commands, including migration discovery.
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::migrate!()
            .run_direct(&mut *tx)
            .await
            .map_err(|_| Error::Storage)?;
        tx.commit().await?;
        Ok(Self { dir, pool })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Keep this handle alive for the foreground daemon's entire lifetime.
    /// Local commands may open the database without taking this lock.
    pub fn try_lock(&self) -> Result<File> {
        let directory = File::open(&self.dir)?;
        match directory.try_lock() {
            Ok(()) => Ok(directory),
            Err(TryLockError::WouldBlock) => Err(Error::Locked),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub async fn save_pairing(&self, pairing: &Pairing) -> Result<()> {
        server_origin(&pairing.origin)?;
        let saved = sqlx::query(
            "INSERT INTO machine (origin, workspace_id, daemon_id, token)
             VALUES (?, ?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(&pairing.origin)
        .bind(pairing.workspace_id.to_string())
        .bind(pairing.daemon_id.to_string())
        .bind(pairing.token.0.as_slice())
        .execute(&self.pool)
        .await?;
        if saved.rows_affected() != 1 {
            return Err(Error::AlreadyPaired);
        }
        Ok(())
    }

    pub async fn pairing(&self) -> Result<Option<Pairing>> {
        let row: Option<(String, String, String, Vec<u8>)> =
            sqlx::query_as("SELECT origin, workspace_id, daemon_id, token FROM machine")
                .fetch_optional(&self.pool)
                .await?;
        let Some((origin, workspace, daemon, token)) = row else {
            return Ok(None);
        };
        server_origin(&origin)?;
        Ok(Some(Pairing {
            origin,
            workspace_id: workspace.parse()?,
            daemon_id: daemon.parse()?,
            token: Secret(token.try_into().map_err(|_| Error::InvalidData)?),
        }))
    }
}

#[cfg(unix)]
fn private_directory(path: &Path) -> Result<PathBuf> {
    use std::{
        fs::{self, DirBuilder, OpenOptions},
        io::ErrorKind,
        os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        path::Component,
    };

    let uid = rustix::process::geteuid().as_raw();
    // Strip trailing separators before lstat ("link/" follows a symlink
    // even with symlink_metadata). Reject traversal before creating anything.
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(Error::UnsafeStorage);
    }
    let path: PathBuf = std::path::absolute(path)?.components().collect();
    let root_uid = fs::metadata("/")?.uid();
    // Walk before creating each child. Never follow an intermediate symlink
    // or trust another user to keep our private directory in place.
    for entry in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = match entry.symlink_metadata() {
            Ok(meta) => meta,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if let Err(error) = DirBuilder::new().mode(0o700).create(entry)
                    && error.kind() != ErrorKind::AlreadyExists
                {
                    return Err(error.into());
                }
                entry.symlink_metadata()?
            }
            Err(error) => return Err(error.into()),
        };
        if !meta.is_dir()
            || ![uid, root_uid].contains(&meta.uid())
            || (meta.mode() & 0o022 != 0 && meta.mode() & 0o1000 == 0)
            || (entry == path && (meta.uid() != uid || meta.mode() & 0o7777 != 0o700))
        {
            return Err(Error::UnsafeStorage);
        }
    }
    let dir = path.canonicalize()?;
    let db = dir.join("daemon.db");
    // Create exclusively with the right mode before SQLite sees the file.
    // Avoid opening and closing an existing database outside SQLite, which
    // would release any POSIX record locks held by this process.
    if let Err(error) = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&db)
        && error.kind() != ErrorKind::AlreadyExists
    {
        return Err(error.into());
    }
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let meta = match dir.join(format!("daemon.db{suffix}")).symlink_metadata() {
            Ok(meta) => meta,
            Err(error) if !suffix.is_empty() && error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if !meta.is_file()
            || meta.uid() != uid
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != 1
        {
            return Err(Error::UnsafeStorage);
        }
    }
    Ok(dir)
}

// Never store a credential until the platform can enforce owner-only access.
#[cfg(not(unix))]
fn private_directory(_: &Path) -> Result<PathBuf> {
    Err(Error::UnsafeStorage)
}
