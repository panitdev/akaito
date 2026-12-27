//! Versioned messages for the outbound daemon link.
//!
//! Use [Client::encode], [Client::decode], [Server::encode] and [Server::decode]
//! at the transport boundary. Bare serde representations are for local storage.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod codec;
mod validate;

pub use codec::WireError;
pub use validate::terminal_text;

pub const LINK_PATH: &str = "/daemon/v1/link";
pub const VERSION: u32 = 2;
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
pub const PAGE_SIZE: usize = 64;
pub const MAX_RECENT: usize = 16;
pub const MAX_TEXT_CHARS: usize = 16_384;
pub const MAX_NAME_CHARS: usize = 120;
pub const MAX_TITLE_CHARS: usize = 240;
pub const MAX_NATIVE_CHARS: usize = 1_024;
pub const MAX_TOOL_BYTES: usize = 256 * 1024;
pub const MAX_TOOL_REPLY_BYTES: usize = 6 * 1024 * 1024;

// Credentials, pairing codes and the frames that contain them have no Debug.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secret(pub [u8; 32]);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Client {
    Pair {
        code: String,
        name: String,
    },
    Login {
        token: Secret,
        runtimes: Vec<Runtime>,
    },
    Register {
        repository_id: Uuid,
        name: String,
        default_branch: Option<String>,
    },
    Sync {
        local: Vec<LocalCursor>,
        after: Option<Uuid>,
    },
    Lost {
        run_id: Uuid,
    },
    Poll {
        can_start: bool,
        can_steer: Vec<Uuid>,
    },
    StartAck {
        command_id: Uuid,
        run_id: Uuid,
        secret: Secret,
    },
    StopAck {
        command_id: Uuid,
        run_id: Uuid,
    },
    InputAck {
        run_id: Uuid,
        message_id: Uuid,
    },
    ResponseAck {
        run_id: Uuid,
        approval_id: Uuid,
        allowed: bool,
    },
    Tool {
        run_id: Uuid,
        secret: Secret,
        request_id: Uuid,
        // Keep the exact input for the server's strict tool decoder.
        payload: String,
    },
    Event {
        run_id: Uuid,
        seq: i64,
        event: RuntimeEvent,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Server {
    Paired {
        workspace_id: Uuid,
        daemon_id: Uuid,
        token: Secret,
    },
    Welcome {
        workspace_id: Uuid,
        daemon_id: Uuid,
    },
    // Empty struct variants reject extra keys, unlike serde's unit variants.
    Ack {},
    Synced {
        runs: Vec<RemoteCursor>,
        next: Option<Uuid>,
    },
    Work {
        job: Job,
    },
    Launch {
        run_id: Uuid,
        launch: bool,
    },
    ToolReply {
        json: String,
    },
    EventAck {
        run_id: Uuid,
        cursor: i64,
        turn_continues: bool,
    },
    Error {
        code: ErrorCode,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalCursor {
    pub run_id: Uuid,
    pub through: i64,
    pub acked: i64,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteCursor {
    pub run_id: Uuid,
    pub status: RunStatus,
    pub cursor: i64,
    pub turn_continues: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Job {
    Idle {},
    Start(Box<Start>),
    Stop {
        command_id: Uuid,
        run_id: Uuid,
    },
    Input {
        run_id: Uuid,
        message_id: Uuid,
        mode: InputMode,
        body: String,
        /// Bounded context for a home continuation, separate from the human input.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notices: Vec<RecentMessage>,
    },
    Respond {
        run_id: Uuid,
        approval_id: Uuid,
        allow: bool,
    },
}

/// IDs are opaque. The daemon looks up its own repository, checkout and
/// native session locally. All display and prompt text is untrusted.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub command_id: Uuid,
    pub run_id: Uuid,
    pub repository_id: Uuid,
    pub session_id: Uuid,
    pub department_id: Uuid,
    pub department_name: String,
    pub actor_id: Uuid,
    pub actor_name: String,
    pub runtime: Runtime,
    pub role: Role,
    pub issue: Option<IssueContext>,
    pub origin_message_id: Option<Uuid>,
    pub prompt: String,
    pub recent: Vec<RecentMessage>,
    pub last_result: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssueContext {
    pub id: Uuid,
    pub worktree_id: Uuid,
    pub number: i64,
    pub title: String,
    pub body: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecentMessage {
    pub role: ActorKind,
    pub name: String,
    pub text: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeEvent {
    TurnStarted {
        native_ref: Option<String>,
        history_lost: bool,
        can_steer: bool,
        checkout: Option<Checkout>,
    },
    TextDelta {
        text: String,
    },
    ToolStarted {
        native_id: String,
        name: String,
        summary: String,
    },
    ToolUpdated {
        native_id: String,
        summary: String,
    },
    ToolFinished {
        native_id: String,
        summary: String,
    },
    RequestPending {
        approval_id: Uuid,
        native_id: String,
        kind: String,
        summary: String,
        expires_at: i64,
    },
    RequestWithdrawn {
        approval_id: Uuid,
    },
    Usage {
        input_tokens: i64,
        output_tokens: i64,
    },
    TurnFinished {
        outcome: Outcome,
        native_stop_reason: Option<String>,
        result: String,
    },
    RuntimeDisconnected {
        reason: String,
        proven_stopped: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    pub base_revision: String,
    pub branch: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    Fake,
    Codex,
    #[serde(rename = "opencode")]
    OpenCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Coordinator,
    Worker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    Human,
    Coordinator,
    Worker,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    Prompt,
    Steer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    Canceled,
    Interrupted,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Starting,
    Running,
    WaitingApproval,
    Canceling,
    Succeeded,
    Failed,
    Canceled,
    Interrupted,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidInput,
    UnsupportedVersion,
    TooLarge,
    Unauthorized,
    Revoked,
    Forbidden,
    NotFound,
    IdempotencyConflict,
    Busy,
    RunActive,
    RunUnknown,
    IssueLimitReached,
    DepartmentNameTaken,
    ActorNameTaken,
    Internal,
}
