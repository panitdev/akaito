//! A run-scoped local MCP server. The link owner alone knows the run credential.

mod client;
pub(super) mod json;
mod rpc;
mod tools;

use std::{
    fs,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::SocketAddr,
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use akaito_protocol::{ErrorCode, Role};
use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio::{
    net::UnixListener,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use uuid::Uuid;

use super::Context;
use crate::{Error, Result};

pub use client::{SECRET_ENV, SOCKET_ENV, call, relay_stdio, secret_hex};
pub(super) use tools::{tool_names, validate_arguments};

const MAX_CONNECTIONS: usize = 4;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// One invocation, with a stable request UUID for link retries. Before
/// forwarding an unsent call, check that reply.is_closed() is false.
pub struct ToolCall {
    pub run_id: Uuid,
    pub request_id: Uuid,
    pub payload: String,
    pub reply: oneshot::Sender<std::result::Result<String, ErrorCode>>,
}

struct Session {
    secret: String,
    run_id: Uuid,
    role: Role,
    issue_id: Option<Uuid>,
    calls: mpsc::Sender<ToolCall>,
    revoked: AtomicBool,
}

fn private_directory(dir: &Path) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7777 != 0o700
        || dir.canonicalize()? != dir
    {
        return Err(Error::UnsafeStorage);
    }
    Ok(())
}

/// Use the store's already verified private data directory. Never fall
/// back to a shared directory when the Unix socket path is too long.
pub fn socket_path(dir: &Path) -> Result<PathBuf> {
    private_directory(dir)?;
    let nonce = getrandom::u64().map_err(|_| Error::Io)?;
    let path = dir.join(format!("m{nonce:016x}"));
    SocketAddr::from_pathname(&path)?;
    Ok(path)
}

struct SocketFile {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl Drop for SocketFile {
    fn drop(&mut self) {
        if let Ok(meta) = self.path.symlink_metadata()
            && meta.file_type().is_socket()
            && meta.dev() == self.device
            && meta.ino() == self.inode
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Keep this handle until the run loses authority or ends. Use close()
/// to wait until all connections and outstanding reply receivers are gone.
#[must_use]
pub struct Server(JoinHandle<()>);

impl Server {
    pub fn start(context: &Context, calls: mpsc::Sender<ToolCall>) -> Result<Self> {
        let path = &context.mcp().socket;
        private_directory(path.parent().ok_or(Error::UnsafeStorage)?)?;
        // Bind exclusively. A collision never permits removing a stale name.
        let listener = UnixListener::bind(path)?;
        let meta = path.symlink_metadata()?;
        if !meta.file_type().is_socket()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.nlink() != 1
        {
            return Err(Error::UnsafeStorage);
        }
        let socket = SocketFile {
            path: path.clone(),
            device: meta.dev(),
            inode: meta.ino(),
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        // Do not retain a Context clone here. That would keep the event
        // channel alive after the adapter disappeared.
        let session = Session {
            secret: secret_hex(context.mcp()),
            run_id: context.start().run_id,
            role: context.start().role,
            issue_id: context.start().issue.as_ref().map(|issue| issue.id),
            calls,
            revoked: AtomicBool::new(false),
        };
        Ok(Self(tokio::spawn(async move {
            let _socket = socket;
            let mut connections = FuturesUnordered::new();
            // All connection futures belong to this task. No detached tasks
            // can deliver a call after shutdown.
            loop {
                tokio::select! {
                    biased;
                    _ = session.calls.closed() => break,
                    _ = connections.next(), if !connections.is_empty() => {
                        if session.revoked.load(Ordering::Relaxed) {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break };
                        if connections.len() < MAX_CONNECTIONS {
                            connections.push(rpc::serve(stream, &session, CALL_TIMEOUT));
                        }
                    }
                }
            }
        })))
    }

    pub async fn close(mut self) {
        self.0.abort();
        let _ = (&mut self.0).await;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.0.abort();
    }
}
