//! Owner-facing machines, run progress and approvals. See docs/daemon-api.md.

mod http;
pub(crate) use http::routes;

use axum::{
    Json,
    extract::{
        Query,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response,
};
use pyratite::Identity;
use serde::{Deserialize, Deserializer, Serialize, de};
use uuid::Uuid;

pub use crate::product::views::{PAGE_SIZE, Page};
use crate::{
    product::{ErrorCode, departments::Runtime, object_input, string_enum},
    workspace::expected_owner,
};

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct Empty {}
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct DecisionInput {
        #[serde(deserialize_with = "string_enum")]
        pub decision: Decision,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Decision {
    AllowOnce,
    Deny,
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct PageQuery {
        pub before: Option<Uuid>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct ApprovalQuery {
        pub before: Option<Uuid>,
        pub run_id: Option<Uuid>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct EventsQuery {
        #[serde(default, deserialize_with = "cursor")]
        pub after: i64,
    }
}

fn cursor<'de, D: Deserializer<'de>>(input: D) -> Result<i64, D::Error> {
    let value = i64::deserialize(input)?;
    if value < 0 {
        return Err(de::Error::custom("invalid_cursor"));
    }
    Ok(value)
}

/// All three owner mutations require the form's original identity and
/// accept no query parameters. Keep extractor details out of error bodies.
pub fn mutation<T>(
    headers: &HeaderMap,
    identity: &Identity,
    query: Result<Query<Empty>, QueryRejection>,
    body: Result<Json<T>, JsonRejection>,
) -> response::Result<T> {
    expected_owner(headers, identity)?;
    // Axum checks parameter syntax but also accepts +json subtypes and
    // looks at only the first Content-Type.
    let mut types = headers.get_all(header::CONTENT_TYPE).iter();
    let media_type = types
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next());
    if !media_type.is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        || types.next().is_some()
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE.into());
    }
    query.map_err(|_| ErrorCode::InvalidInput)?;
    match body {
        Ok(Json(input)) => Ok(input),
        Err(error) if error.status() == StatusCode::UNPROCESSABLE_ENTITY => {
            Err(ErrorCode::InvalidInput.into())
        }
        Err(error) => Err(error.status().into()),
    }
}

// Only this response carries a pairing code. Keep it out of Debug logs.
#[derive(Serialize)]
pub struct PairingCode {
    pub code: String,
    pub expires_at: i64,
}

#[derive(Debug, Serialize)]
pub struct Revocation {
    pub id: String,
    pub revoked_at: i64,
}

#[derive(Debug, Serialize)]
pub struct MachineView {
    pub id: String,
    pub name: String,
    pub paired_at: i64,
    pub last_seen_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub status: MachineStatus,
    pub runtimes: Vec<Runtime>,
    pub repositories: Vec<RepositoryView>,
    pub repositories_next_before: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineStatus {
    Online,
    Offline,
    Revoked,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct RepositoryView {
    pub id: String,
    pub name: String,
    pub default_branch: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ApprovalView {
    pub id: String,
    pub run_id: String,
    pub issue_id: Option<String>,
    pub department_id: String,
    pub actor_id: String,
    pub kind: String,
    pub summary: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub decision: Option<RecordedDecision>,
    pub decided_by: Option<String>,
    pub decided_at: Option<i64>,
    pub withdrawn_at: Option<i64>,
    pub responded_at: Option<i64>,
    pub allowed: Option<bool>,
}

/// History includes automatic decisions that the owner cannot submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum RecordedDecision {
    AllowOnce,
    Deny,
    Expired,
    Canceled,
}

#[derive(Debug, Serialize)]
pub struct EventPage {
    pub items: Vec<EventView>,
    pub next_after: i64,
}

#[derive(Debug, Serialize)]
pub struct EventView {
    pub seq: i64,
    pub created_at: i64,
    pub event: ProgressEvent,
}

// Keep ordinary totals numeric and preserve every digit above JS safe range.
fn usage_count<S: serde::Serializer>(count: &i64, serializer: S) -> Result<S::Ok, S::Error> {
    if *count > 9_007_199_254_740_991 {
        serializer.collect_str(count)
    } else {
        serializer.serialize_i64(*count)
    }
}

/// Expose only display fields. Native IDs, checkout metadata, stop
/// reasons and raw event payloads stay on the server.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProgressEvent {
    TurnStarted {
        history_lost: bool,
        can_steer: bool,
    },
    TextDelta {
        text: String,
    },
    ToolStarted {
        name: String,
        summary: String,
    },
    ToolUpdated {
        summary: String,
    },
    ToolFinished {
        summary: String,
    },
    RequestPending {
        approval_id: String,
        kind: String,
        summary: String,
        expires_at: i64,
    },
    RequestWithdrawn {
        approval_id: String,
    },
    Usage {
        #[serde(serialize_with = "usage_count")]
        input_tokens: i64,
        #[serde(serialize_with = "usage_count")]
        output_tokens: i64,
    },
    TurnFinished {
        outcome: Outcome,
    },
    RuntimeDisconnected {
        proven_stopped: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    Canceled,
    Interrupted,
    Unknown,
}
