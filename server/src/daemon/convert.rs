use akaito_protocol::{self as protocol, RuntimeEvent};

use super::api::{Outcome, ProgressEvent};
use crate::product::{ErrorCode, departments::Runtime, runs::RunStatus, views::ActorKind};

impl From<ErrorCode> for protocol::ErrorCode {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::Unauthorized => Self::Unauthorized,
            ErrorCode::Forbidden => Self::Forbidden,
            ErrorCode::NotFound => Self::NotFound,
            ErrorCode::InvalidInput
            | ErrorCode::LabelLimitReached
            | ErrorCode::RelationLimitReached => Self::InvalidInput,
            ErrorCode::DepartmentNameTaken => Self::DepartmentNameTaken,
            ErrorCode::ActorNameTaken => Self::ActorNameTaken,
            ErrorCode::IdempotencyConflict => Self::IdempotencyConflict,
            ErrorCode::RunActive => Self::RunActive,
            ErrorCode::RunUnknown => Self::RunUnknown,
            ErrorCode::IssueLimitReached => Self::IssueLimitReached,
            ErrorCode::Internal => Self::Internal,
        }
    }
}

impl From<RunStatus> for protocol::RunStatus {
    fn from(status: RunStatus) -> Self {
        match status {
            RunStatus::Queued => Self::Queued,
            RunStatus::Starting => Self::Starting,
            RunStatus::Running => Self::Running,
            RunStatus::WaitingApproval => Self::WaitingApproval,
            RunStatus::Canceling => Self::Canceling,
            RunStatus::Succeeded => Self::Succeeded,
            RunStatus::Failed => Self::Failed,
            RunStatus::Canceled => Self::Canceled,
            RunStatus::Interrupted => Self::Interrupted,
            RunStatus::Unknown => Self::Unknown,
        }
    }
}

impl From<protocol::Outcome> for RunStatus {
    fn from(outcome: protocol::Outcome) -> Self {
        match outcome {
            protocol::Outcome::Succeeded => Self::Succeeded,
            protocol::Outcome::Failed => Self::Failed,
            protocol::Outcome::Canceled => Self::Canceled,
            protocol::Outcome::Interrupted => Self::Interrupted,
            protocol::Outcome::Unknown => Self::Unknown,
        }
    }
}

impl From<Runtime> for protocol::Runtime {
    fn from(runtime: Runtime) -> Self {
        match runtime {
            Runtime::Fake => Self::Fake,
            Runtime::Codex => Self::Codex,
            Runtime::OpenCode => Self::OpenCode,
        }
    }
}

impl From<protocol::Runtime> for Runtime {
    fn from(runtime: protocol::Runtime) -> Self {
        match runtime {
            protocol::Runtime::Fake => Self::Fake,
            protocol::Runtime::Codex => Self::Codex,
            protocol::Runtime::OpenCode => Self::OpenCode,
        }
    }
}

impl From<ActorKind> for protocol::ActorKind {
    fn from(kind: ActorKind) -> Self {
        match kind {
            ActorKind::Human => Self::Human,
            ActorKind::Coordinator => Self::Coordinator,
            ActorKind::Worker => Self::Worker,
            ActorKind::System => Self::System,
        }
    }
}

impl From<protocol::Outcome> for Outcome {
    fn from(outcome: protocol::Outcome) -> Self {
        match outcome {
            protocol::Outcome::Succeeded => Self::Succeeded,
            protocol::Outcome::Failed => Self::Failed,
            protocol::Outcome::Canceled => Self::Canceled,
            protocol::Outcome::Interrupted => Self::Interrupted,
            protocol::Outcome::Unknown => Self::Unknown,
        }
    }
}

impl From<RuntimeEvent> for ProgressEvent {
    fn from(event: RuntimeEvent) -> Self {
        // Name even the private fields so new wire fields require a visibility decision.
        match event {
            RuntimeEvent::TurnStarted {
                native_ref: _,
                history_lost,
                can_steer,
                checkout: _,
            } => Self::TurnStarted {
                history_lost,
                can_steer,
            },
            RuntimeEvent::TextDelta { text } => Self::TextDelta { text },
            RuntimeEvent::ToolStarted {
                native_id: _,
                name,
                summary,
            } => Self::ToolStarted { name, summary },
            RuntimeEvent::ToolUpdated {
                native_id: _,
                summary,
            } => Self::ToolUpdated { summary },
            RuntimeEvent::ToolFinished {
                native_id: _,
                summary,
            } => Self::ToolFinished { summary },
            RuntimeEvent::RequestPending {
                approval_id,
                native_id: _,
                kind,
                summary,
                expires_at,
            } => Self::RequestPending {
                approval_id: approval_id.to_string(),
                kind,
                summary,
                expires_at,
            },
            RuntimeEvent::RequestWithdrawn { approval_id } => Self::RequestWithdrawn {
                approval_id: approval_id.to_string(),
            },
            RuntimeEvent::Usage {
                input_tokens,
                output_tokens,
            } => Self::Usage {
                input_tokens,
                output_tokens,
            },
            RuntimeEvent::TurnFinished {
                outcome,
                native_stop_reason: _,
                result: _,
            } => Self::TurnFinished {
                outcome: outcome.into(),
            },
            RuntimeEvent::RuntimeDisconnected {
                reason: _,
                proven_stopped,
            } => Self::RuntimeDisconnected { proven_stopped },
        }
    }
}
