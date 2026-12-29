//! Owner-facing types. A UUID is the only wire value interpolated into a path.
use serde::Deserialize;
use std::collections::HashSet;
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
pub struct Selection {
    pub provider: String,
    pub model: String,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Wakeup {
    pub request_id: Uuid,
    pub daemon_id: Uuid,
    pub ended_at: Option<i64>,
    pub outcome: Option<String>,
    pub run_id: Option<Uuid>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Providers {
    pub available: bool,
    pub openai: ProviderConfig,
    pub anthropic: ProviderConfig,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct ProviderConfig {
    pub configured: bool,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Department {
    pub coordinator_config: Option<Selection>,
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
    pub run_id: Option<Uuid>,
    #[serde(default)]
    pub updated_at: i64,
    pub id: Uuid,
    pub department_id: Uuid,
    pub department_name: String,
    pub title: String,
    pub number: u64,
    pub status: String,
    pub priority: Option<String>,
    pub opened_by: Actor,
    pub initiated_by: Actor,
    pub worker: Option<Actor>,
    pub latest_run: Option<Run>,
    pub origin_message_id: Option<Uuid>,
}

pub fn valid_priority(value: &str) -> bool {
    matches!(value, "none" | "urgent" | "high" | "medium" | "low")
}

fn single_line(value: &str, limit: usize) -> bool {
    !value.contains(char::is_control)
        && !value.contains(['\u{2028}', '\u{2029}'])
        && !value.trim().is_empty()
        && value.trim().chars().count() <= limit
}

pub fn valid_issue_title(value: &str) -> bool {
    single_line(value, 240)
}

pub fn valid_issue_body(value: &str) -> bool {
    value.chars().count() <= 16_384
        && !value.contains(|ch: char| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
}

pub fn valid_label(value: &str) -> bool {
    single_line(value.trim(), 40)
}

impl Issue {
    pub fn valid_fields(&self) -> bool {
        // Read legacy titles as the web does. New writes must be single-line.
        !self.title.trim().is_empty()
            && self.priority.as_deref().is_none_or(valid_priority)
            && matches!(
                self.status.as_str(),
                "open" | "in_progress" | "in_review" | "done" | "canceled"
            )
            && (1..(1 << 53)).contains(&self.number)
            && !self.department_name.trim().is_empty()
    }
}

fn valid_issues(items: &[Issue]) -> bool {
    let mut ids = HashSet::new();
    items.len() <= 50 && items.iter().all(|i| ids.insert(i.id) && i.valid_fields())
}

impl Page<Issue> {
    pub fn valid_candidates(&self) -> bool {
        valid_issues(&self.items)
            && self
                .next_before
                .is_none_or(|cursor| self.items.last().is_some_and(|last| last.id == cursor))
    }
}

#[derive(Clone, Deserialize, PartialEq)]
pub struct Run {
    pub origin_message_id: Option<Uuid>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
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
#[derive(Clone, Deserialize, Debug, PartialEq)]
pub struct CallActor {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
}

impl CallActor {
    fn valid_agent(&self, owner: Uuid) -> bool {
        self.id != owner
            && !self.name.trim().is_empty()
            && matches!(self.kind.as_str(), "worker" | "coordinator")
    }

    fn valid_sender(&self, owner: Uuid) -> bool {
        self.valid_agent(owner)
            || (self.kind == "human" && self.id == owner && !self.name.trim().is_empty())
    }
}

#[derive(Clone, Copy, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallState {
    Pending,
    Delivered,
    Missed,
}

impl CallState {
    fn valid_recipient(self, actor: Option<&CallActor>, owner: Uuid) -> bool {
        match actor {
            Some(a) => a.valid_agent(owner),
            None => self == Self::Missed,
        }
    }
}

#[derive(Clone, Deserialize, Debug, PartialEq)]
pub struct Recipient {
    pub actor: Option<CallActor>,
    pub state: CallState,
}

#[derive(Clone, Deserialize, Debug, PartialEq)]
pub struct CallIssue {
    pub id: Uuid,
    pub number: i64,
    pub title: String,
}

#[derive(Clone, Deserialize, Debug, PartialEq)]
pub struct AgentCall {
    // Call IDs are opaque delivery cursors.
    pub id: String,
    pub message_id: Uuid,
    pub exchange_id: Uuid,
    pub sender: CallActor,
    pub target: Option<CallActor>,
    pub issue: CallIssue,
    pub body: String,
    pub mentions: Vec<Mention>,
    pub state: CallState,
    pub created_at: i64,
}

impl AgentCall {
    pub fn valid(&self, owner: Uuid) -> bool {
        const MAX_SAFE: i64 = (1 << 53) - 1;
        if self.id.trim().is_empty()
            || !self.sender.valid_sender(owner)
            || !self.state.valid_recipient(self.target.as_ref(), owner)
            || !(1..=MAX_SAFE).contains(&self.issue.number)
            || self.issue.title.trim().is_empty()
            || !(0..=MAX_SAFE).contains(&self.created_at)
            || self.body.encode_utf16().count() > 32768
            || self.mentions.len() > 64
        {
            return false;
        }
        match &self.target {
            None if self.sender.kind != "coordinator" => return false,
            Some(to) if to.id == self.sender.id || to.kind == self.sender.kind => return false,
            _ => {}
        }
        if self.mentions.is_empty() {
            return true;
        }
        let body: Vec<_> = self.body.chars().collect();
        let mut end = 0;
        for m in &self.mentions {
            if m.start < end
                || m.start >= m.end
                || m.end > body.len()
                || body[m.start] != '@'
                || !matches!(m.kind.as_str(), "worker" | "coordinator" | "department")
                || m.name.trim().is_empty()
            {
                return false;
            }
            end = m.end;
        }
        true
    }
}

#[derive(Clone, Deserialize, Debug, Default, PartialEq)]
pub struct CallHistory {
    pub items: Vec<AgentCall>,
    pub next_before: Option<String>,
    #[serde(skip)]
    pub oldest: Option<String>,
}

impl CallHistory {
    /// Validate a single server page before joining it to earlier pages.
    pub fn valid(&self, owner: Uuid, before: Option<&str>) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.items.len() <= 50
            && self
                .items
                .iter()
                .all(|c| Some(c.id.as_str()) != before && seen.insert(&c.id) && c.valid(owner))
            && self
                .next_before
                .as_ref()
                .is_none_or(|cursor| self.items.last().is_some_and(|last| last.id == *cursor))
    }
}

impl Thread {
    pub fn valid_recipients(&self, owner: Uuid) -> bool {
        self.messages
            .items
            .iter()
            .flat_map(|m| &m.addressed_to)
            .all(|r| r.state.valid_recipient(r.actor.as_ref(), owner))
    }
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Message {
    #[serde(default)]
    pub addressed_to: Vec<Recipient>,
    pub initiated_by: Option<Actor>,
    pub run_id: Option<Uuid>,
    pub source_run_id: Option<Uuid>,
    pub delivery_run_id: Option<Uuid>,
    #[serde(default)]
    pub kind: String,
    pub stream: Option<String>,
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
#[derive(Clone, Deserialize, Debug, PartialEq)]
pub struct Mention {
    pub actor_id: Uuid,
    pub kind: String,
    pub start: usize,
    pub end: usize,
    pub name: String,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Activity {
    pub initiated_by: Actor,
    pub run_id: Option<Uuid>,
    pub before: Option<String>,
    pub id: Uuid,
    pub action: String,
    pub actor: Actor,
    pub after: Option<String>,
    pub created_at: i64,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Approval {
    pub created_at: i64,
    pub responded_at: Option<i64>,
    pub withdrawn_at: Option<i64>,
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
    pub last_seen_at: Option<i64>,
    pub id: Uuid,
    pub name: String,
    pub status: String,
    pub runtimes: Vec<String>,
    pub repositories: Vec<Repo>,
    pub repositories_next_before: Option<Uuid>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Repo {
    pub default_branch: Option<String>,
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
    pub pending_wakeup: Option<Wakeup>,
    pub last_wakeup: Option<Wakeup>,
    pub department: Department,
    pub thread: Thread,
}
#[derive(Clone, Deserialize, PartialEq)]
pub struct Detail {
    pub issue: Issue,
    pub body: String,
    pub labels: Option<Vec<String>>,
    pub known_labels: Option<Vec<String>>,
    pub related: Option<Vec<Issue>>,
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
    pub delivery: Option<String>,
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

pub const THREAD_LIMIT: usize = 300;
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Stream {
    Comments,
    Log,
}
impl Stream {
    pub fn key(self) -> &'static str {
        match self {
            Self::Comments => "comments",
            Self::Log => "log",
        }
    }
    pub(crate) fn accepts(self, thread: &Thread) -> bool {
        thread
            .messages
            .items
            .iter()
            .all(|m| m.stream.as_deref().unwrap_or("log") == self.key())
    }
}

impl Detail {
    pub fn valid_fields(&self) -> bool {
        fn labels(items: &[String], limit: usize) -> bool {
            let mut names = HashSet::new();
            items.len() <= limit && items.iter().all(|s| valid_label(s) && names.insert(s))
        }

        self.issue.valid_fields()
            && self.body.encode_utf16().count() <= 32_768
            && self.labels.as_deref().is_none_or(|items| labels(items, 16))
            && self
                .known_labels
                .as_deref()
                .is_none_or(|items| labels(items, 256))
            && self.related.as_deref().is_none_or(|items| {
                valid_issues(items) && !items.iter().any(|other| other.id == self.issue.id)
            })
    }

    /// Only the log supplies activity and attempt order. Keep paging cursors
    /// separate and attach both message pages for the timeline walk.
    pub fn with_comments(&self, comments: &Self) -> crate::Result<Self> {
        if self.issue.id != comments.issue.id
            || self.issue.department_id != comments.issue.department_id
            || !Stream::Log.accepts(&self.thread)
            || !Stream::Comments.accepts(&comments.thread)
        {
            return Err(crate::Error::Invalid);
        }
        let mut merged = self.clone();
        merged
            .thread
            .messages
            .items
            .extend_from_slice(&comments.thread.messages.items);
        Ok(merged)
    }
}
impl Approval {
    pub fn awaiting_response(&self) -> bool {
        self.responded_at.is_none() && self.withdrawn_at.is_none()
    }
    pub fn matches_run(&self, run: &Run, issue: Option<Uuid>) -> bool {
        run.id == self.run_id
            && run.actor.id == self.actor_id
            && run.actor.department_id == Some(self.department_id)
            && issue == self.issue_id
    }
    pub fn matches_issue(&self, issue: &Issue) -> bool {
        self.department_id == issue.department_id
            && issue.worker.as_ref().is_some_and(|w| w.id == self.actor_id)
            && issue.latest_run.as_ref().is_some_and(|r| {
                self.matches_run(r, Some(issue.id))
                    && r.status == "waiting_approval"
                    && r.ended_at.is_none()
            })
    }
}
