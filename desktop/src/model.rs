//! Owner-facing types. A UUID is the only wire value interpolated into a path.
use serde::Deserialize;
use uuid::Uuid;

#[derive(Clone, Deserialize)]
pub struct Account {
    pub identity_id: Uuid,
    pub name: String,
    pub workspaces: Vec<Workspace>,
}
#[derive(Clone, Deserialize)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub actor_id: Uuid,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Actor {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub department_id: Option<Uuid>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Repository {
    pub id: Uuid,
    pub name: String,
    pub daemon_id: Uuid,
    pub daemon_name: String,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Department {
    pub id: Uuid,
    pub name: String,
    pub coordinator: Actor,
    pub repository: Repository,
    pub runtime: String,
    pub run_limit: u8,
    pub active_runs: u32,
    pub name_overridden: bool,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Issue {
    pub id: Uuid,
    pub department_id: Uuid,
    pub department_name: String,
    pub title: String,
    pub number: u64,
    pub status: String,
    pub opened_by: Actor,
    pub initiated_by: Actor,
    pub worker: Option<Actor>,
    pub latest_run: Option<Run>,
    pub origin_message_id: Option<Uuid>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Run {
    pub id: Uuid,
    pub actor: Actor,
    pub initiated_by: Actor,
    pub status: String,
    pub created_at: i64,
}
impl Run {
    pub fn active(&self) -> bool {
        matches!(
            self.status.as_str(),
            "queued" | "starting" | "running" | "waiting_approval" | "canceling"
        )
    }
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Message {
    pub id: Uuid,
    pub actor: Actor,
    pub body: String,
    pub created_at: i64,
    pub delivery: String,
    pub mentions: Vec<Mention>,
    pub linked_issue_id: Option<Uuid>,
    /// The worker and outcome an issue notice reports, not the current ones.
    pub source_worker_name: Option<String>,
    pub source_status: Option<String>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Mention {
    pub start: usize,
    pub end: usize,
    pub name: String,
}
impl Message {
    pub fn text(&self) -> String {
        let chars: Vec<char> = self.body.chars().collect();
        let mut start = 0;
        let mut text = String::new();
        for m in &self.mentions {
            if m.start < start || m.start >= m.end || m.end > chars.len() {
                return self.body.clone();
            }
            text.extend(&chars[start..m.start]);
            text.push('@');
            text.push_str(&m.name);
            start = m.end;
        }
        text.extend(&chars[start..]);
        text
    }
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Activity {
    pub id: Uuid,
    pub action: String,
    pub actor: Actor,
    pub after: Option<String>,
    pub created_at: i64,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Approval {
    pub id: Uuid,
    pub run_id: Uuid,
    pub actor_id: Uuid,
    pub department_id: Uuid,
    pub issue_id: Option<Uuid>,
    pub summary: String,
    pub kind: String,
    pub expires_at: i64,
    pub decision: Option<String>,
    pub decided_by: Option<Uuid>,
    pub allowed: Option<bool>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Machine {
    pub id: Uuid,
    pub name: String,
    pub status: String,
    pub runtimes: Vec<String>,
    pub repositories: Vec<Repo>,
    pub repositories_next_before: Option<Uuid>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Repo {
    pub id: Uuid,
    pub name: String,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_before: Option<Uuid>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Thread {
    pub messages: Page<Message>,
    pub attempts: Page<Run>,
    pub activity: Page<Activity>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Home {
    pub department: Department,
    pub thread: Thread,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Detail {
    pub issue: Issue,
    pub body: String,
    pub repository: Repository,
    pub branch: Option<String>,
    pub thread: Thread,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Event {
    pub seq: u64,
    pub event: Step,
}
#[derive(Clone, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    TurnStarted {
        history_lost: bool,
        can_steer: bool,
    },
    TextDelta {
        text: String,
    },
    ToolStarted {
        summary: String,
    },
    ToolUpdated {
        summary: String,
    },
    ToolFinished {
        summary: String,
    },
    Usage {
        #[serde(deserialize_with = "count")]
        input_tokens: u64,
        #[serde(deserialize_with = "count")]
        output_tokens: u64,
    },
    RequestPending {
        approval_id: Uuid,
    },
    TurnFinished {
        outcome: String,
    },
    RuntimeDisconnected {
        proven_stopped: bool,
    },
    RequestWithdrawn {
        approval_id: Uuid,
    },
    /// A newer server must not hide the rest of the page.
    #[serde(other)]
    Unknown,
}

// Totals above JavaScript's safe range arrive as decimal strings.
fn count<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Count {
        Number(u64),
        Text(String),
    }
    match Count::deserialize(input)? {
        Count::Number(value) => Ok(value),
        Count::Text(value) => value.parse().map_err(serde::de::Error::custom),
    }
}
#[derive(Deserialize)]
pub struct Receipt {
    pub issue_id: Option<Uuid>,
    pub department_id: Uuid,
    pub run_id: Option<Uuid>,
    pub message_id: Option<Uuid>,
}
#[derive(Deserialize)]
pub struct Pairing {
    pub code: String,
    pub expires_at: i64,
}
