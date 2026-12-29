mod calls;
mod summaries;
mod thread;

use serde::Serialize;
use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use super::{
    departments::Runtime,
    issues::{IssueStatus, MessageStream},
    runs::{Delivery, RunStatus},
};

pub const PAGE_SIZE: i64 = 50;

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct DepartmentQuery {
        pub before: Option<Uuid>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct CallQuery {
        pub before: Option<String>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct IssueQuery {
        pub before: Option<Uuid>,
        pub department_id: Option<Uuid>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct CandidateQuery {
        pub q: String,
        pub before: Option<Uuid>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct ThreadQuery {
        pub stream: Option<MessageStream>,
        pub messages_before: Option<Uuid>,
        pub attempts_before: Option<Uuid>,
        pub activity_before: Option<Uuid>,
    }
}

#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_before: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum ActorKind {
    Human,
    Coordinator,
    Worker,
    System,
}

#[derive(Debug, Serialize)]
pub struct ActorView {
    pub id: String,
    pub kind: ActorKind,
    pub name: String,
    pub department_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RepositoryView {
    pub id: String,
    pub name: String,
    pub daemon_id: String,
    pub daemon_name: String,
}

#[derive(Debug, Serialize)]
pub struct DepartmentView {
    pub id: String,
    pub name: String,
    pub coordinator: ActorView,
    pub coordinator_config: Option<super::departments::Coordinator>,
    pub name_overridden: bool,
    pub repository: RepositoryView,
    pub runtime: Runtime,
    pub run_limit: u8,
    pub active_runs: i64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Wakeup {
    pub request_id: String,
    pub daemon_id: String,
    pub source_run_id: String,
    pub note: String,
    pub expires_at: i64,
    pub outcome: Option<String>,
    pub ended_at: Option<i64>,
    pub run_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DepartmentDetail {
    pub department: DepartmentView,
    pub pending_wakeup: Option<Wakeup>,
    pub last_wakeup: Option<Wakeup>,
    pub thread: Thread,
}

#[derive(Debug, Serialize)]
pub struct IssueView {
    pub id: String,
    pub department_id: String,
    pub department_name: String,
    pub number: i64,
    pub title: String,
    pub status: IssueStatus,
    pub priority: super::issues::Priority,
    pub opened_by: ActorView,
    pub run_id: Option<String>,
    pub initiated_by: ActorView,
    pub origin_message_id: Option<String>,
    pub worker: Option<ActorView>,
    pub latest_run: Option<RunView>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Serialize)]
pub struct IssueDetail {
    pub issue: IssueView,
    pub labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known_labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related: Option<Vec<IssueView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_numbers: Option<Vec<i64>>,
    pub body: String,
    pub repository: RepositoryView,
    pub branch: Option<String>,
    pub thread: Thread,
}

#[derive(Debug, Serialize)]
pub struct Thread {
    pub messages: Page<MessageView>,
    pub attempts: Page<RunView>,
    pub activity: Page<ActivityView>,
}

#[derive(Debug, Serialize)]
pub struct RunView {
    pub id: String,
    pub actor: ActorView,
    pub initiated_by: ActorView,
    pub parent_run_id: Option<String>,
    pub origin_message_id: Option<String>,
    pub status: RunStatus,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum MessageKind {
    Comment,
    Result,
    Notice,
}

#[derive(Debug, Serialize)]
pub struct MessageView {
    pub id: String,
    pub actor: ActorView,
    pub run_id: Option<String>,
    pub initiated_by: ActorView,
    pub kind: MessageKind,
    pub stream: MessageStream,
    pub body: String,
    pub linked_issue_id: Option<String>,
    pub source_run_id: Option<String>,
    pub source_worker_name: Option<String>,
    pub source_status: Option<RunStatus>,
    pub delivery: Delivery,
    pub delivery_run_id: Option<String>,
    pub mentions: Vec<MentionView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addressed_to: Vec<Recipient>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum CallState {
    Pending,
    Delivered,
    Missed,
}

#[derive(Debug, Serialize)]
pub struct CallActor {
    pub id: String,
    pub name: String,
    pub kind: ActorKind,
}

#[derive(Debug, Serialize)]
pub struct Recipient {
    pub actor: Option<CallActor>,
    pub state: CallState,
}

#[derive(Debug, Serialize)]
pub struct CallIssue {
    pub id: String,
    pub number: i64,
    pub title: String,
}

#[derive(Debug, Serialize)]
pub struct CallView {
    pub id: String,
    pub message_id: String,
    pub exchange_id: String,
    pub sender: CallActor,
    pub target: Option<CallActor>,
    pub issue: CallIssue,
    pub body: String,
    pub mentions: Vec<MentionView>,
    pub state: CallState,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum MentionKind {
    Department,
    Coordinator,
    Worker,
}

#[derive(Debug, Clone, Serialize)]
pub struct MentionView {
    pub start: i64,
    pub end: i64,
    pub kind: MentionKind,
    pub actor_id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct ActivityView {
    pub id: String,
    pub issue_id: Option<String>,
    pub actor: ActorView,
    pub run_id: Option<String>,
    pub initiated_by: ActorView,
    pub action: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub created_at: i64,
}

// All page queries fetch one extra row, newest first. Only expose an ID
// when that extra row proves there is more to read.
fn page<T>(
    mut rows: Vec<SqliteRow>,
    read: impl Fn(&SqliteRow) -> sqlx::Result<T>,
) -> sqlx::Result<Page<T>> {
    let next_before = if rows.len() > PAGE_SIZE as usize {
        rows.truncate(PAGE_SIZE as usize);
        Some(rows[PAGE_SIZE as usize - 1].try_get("id")?)
    } else {
        None
    };
    Ok(Page {
        items: rows.iter().map(read).collect::<sqlx::Result<_>>()?,
        next_before,
    })
}

fn actor(row: &SqliteRow) -> sqlx::Result<ActorView> {
    Ok(ActorView {
        id: row.try_get("actor_id")?,
        kind: row.try_get("actor_kind")?,
        name: row.try_get("actor_name")?,
        department_id: row.try_get("actor_department_id")?,
    })
}

fn initiator(row: &SqliteRow) -> sqlx::Result<ActorView> {
    Ok(ActorView {
        id: row.try_get("initiated_by")?,
        kind: ActorKind::Human,
        name: row.try_get("initiator_name")?,
        department_id: None,
    })
}

// Shared by the latest attempt in an issue summary and the full history.
// The attempt's actor can be a retired worker, distinct from today's worker.
const RUN_COLUMNS: &str = "
    r.id AS attempt_id, r.status AS attempt_status, r.created_at AS attempt_created_at,
    r.origin_message_id AS attempt_origin, r.parent_run_id, r.started_at, r.ended_at,
    r.actor_id AS attempt_actor_id, runner.kind AS runner_kind, runner.name AS runner_name,
    runner.department_id AS runner_department, r.initiated_by AS attempt_initiator,
    human.name AS attempt_initiator_name";

fn attempt(row: &SqliteRow) -> sqlx::Result<RunView> {
    Ok(RunView {
        id: row.try_get("attempt_id")?,
        actor: ActorView {
            id: row.try_get("attempt_actor_id")?,
            kind: row.try_get("runner_kind")?,
            name: row.try_get("runner_name")?,
            department_id: row.try_get("runner_department")?,
        },
        initiated_by: ActorView {
            id: row.try_get("attempt_initiator")?,
            kind: ActorKind::Human,
            name: row.try_get("attempt_initiator_name")?,
            department_id: None,
        },
        parent_run_id: row.try_get("parent_run_id")?,
        origin_message_id: row.try_get("attempt_origin")?,
        status: row.try_get("attempt_status")?,
        created_at: row.try_get("attempt_created_at")?,
        started_at: row.try_get("started_at")?,
        ended_at: row.try_get("ended_at")?,
    })
}
