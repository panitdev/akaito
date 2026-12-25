//! Local state for the standalone Akaito daemon.

pub mod driver;
pub mod git;
pub mod journal;
pub mod link;
pub mod runtime;
mod store;

use std::time::{SystemTime, UNIX_EPOCH};

pub use store::{Pairing, Store, server_origin};

pub type Result<T> = std::result::Result<T, Error>;

/// Neither Display nor Debug may expose a token, command payload or local path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(
        "Use a private daemon directory with owner-only files. 데몬 전용 디렉터리와 파일은 소유자만 접근할 수 있어야 합니다."
    )]
    UnsafeStorage,
    #[error("Cannot access the daemon database. 데몬 데이터베이스에 접근할 수 없습니다.")]
    Storage,
    #[error(
        "A daemon already uses this directory. 이 디렉터리를 사용하는 데몬이 이미 실행 중입니다."
    )]
    Locked,
    #[error("This daemon is already paired. 이 데몬은 이미 연결되어 있습니다.")]
    AlreadyPaired,
    #[error("Pair this daemon first. 먼저 이 데몬을 연결하세요.")]
    NotPaired,
    #[error("The server rejected the daemon credential. 서버에서 데몬 인증을 거부했습니다.")]
    CredentialRejected,
    #[error(
        "The server returned a different workspace or daemon. 서버에서 다른 워크스페이스 또는 데몬을 반환했습니다."
    )]
    PairingMismatch,
    #[error("This daemon connection was revoked. 이 데몬의 연결 권한이 취소되었습니다.")]
    Revoked,
    #[error(
        "Use an HTTPS server origin or HTTP on loopback. HTTPS 서버 주소를 사용하세요. HTTP는 루프백에서만 사용할 수 있습니다."
    )]
    InvalidOrigin,
    #[error("The daemon cannot reach the server. 데몬이 서버에 연결할 수 없습니다.")]
    LinkClosed,
    #[error("The server connection timed out. 서버 연결 시간이 초과되었습니다.")]
    LinkTimeout,
    #[error("Unexpected server reply. 서버 응답이 올바르지 않습니다.")]
    LinkProtocol,
    #[error(
        "Check the local Git root, committed revision and repository configuration. 로컬 Git 루트, 커밋된 리비전과 저장소 설정을 확인하세요."
    )]
    Repository,
    #[error(
        "Cannot verify the retained worktree. Inspect it locally before retrying. 보관된 작업 트리를 확인할 수 없습니다. 다시 시도하기 전에 로컬에서 점검하세요."
    )]
    Checkout,
    #[error(
        "This command conflicts with the local journal. 이 명령은 로컬 실행 기록과 충돌합니다."
    )]
    JournalConflict,
    #[error(
        "The local queue is full. Wait for delivery before retrying. 로컬 대기열이 가득 찼습니다. 전송이 끝난 후 다시 시도하세요."
    )]
    JournalFull,
    #[error("Invalid data. 데이터가 올바르지 않습니다.")]
    InvalidData,
    #[error("An I/O operation failed. 입출력 작업에 실패했습니다.")]
    Io,
}

impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}

impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::InvalidData
    }
}

impl From<uuid::Error> for Error {
    fn from(_: uuid::Error) -> Self {
        Self::InvalidData
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
