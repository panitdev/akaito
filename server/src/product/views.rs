use serde::Serialize;
use uuid::Uuid;

use super::{
    departments::Runtime,
    issues::IssueStatus,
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
    pub struct IssueQuery {
        pub before: Option<Uuid>,
        pub department_id: Option<Uuid>,
    }
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct ThreadQuery {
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
    pub name_overridden: bool,
    pub repository: RepositoryView,
    pub runtime: Runtime,
    pub run_limit: u8,
    pub active_runs: i64,
}

#[derive(Debug, Serialize)]
pub struct DepartmentDetail {
    pub department: DepartmentView,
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
    pub body: String,
    pub linked_issue_id: Option<String>,
    pub source_run_id: Option<String>,
    pub delivery: Delivery,
    pub delivery_run_id: Option<String>,
    pub mentions: Vec<MentionView>,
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

#[derive(Debug, Serialize)]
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
