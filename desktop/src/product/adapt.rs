//! Owner responses to the view contract. Time, routing and loaded histories
//! belong to the caller, so refreshing one stream never resets another.
use crate::{
    Index, Progress,
    model::{
        self, Actor, Approval, Department, Detail, Home, Issue, Run, Step, Stream, THREAD_LIMIT,
        Thread,
    },
    types::*,
};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;
#[path = "adapt/composer.rs"]
mod composer;
#[path = "adapt/exchange.rs"]
mod exchange;
#[path = "adapt/issue.rs"]
mod issue;
#[path = "adapt/room.rs"]
mod room;
#[cfg(test)]
#[path = "adapt/tests.rs"]
mod tests;
#[path = "adapt/waiting.rs"]
mod waiting;

pub struct Adapter<'a> {
    pub workspace: Uuid,
    pub index: &'a Index,
    pub progress: &'a HashMap<Uuid, Progress>,
    pub details: &'a HashMap<Uuid, Detail>,
    pub homes: &'a HashMap<Uuid, Home>,
    pub receipts: &'a HashMap<Uuid, Approval>,
    pub now: i64,
    pub ko: bool,
    pub stale: bool,
}
fn person(actor: &Actor) -> Person {
    Person {
        id: actor.id.to_string(),
        name: actor.name.clone(),
        kind: actor.kind.clone(),
    }
}
fn body(message: &model::Message, department: Option<&Department>) -> Vec<TextPart> {
    mention_parts(&message.body, &message.mentions, department)
}
fn mention_parts(
    text: &str,
    mentions: &[model::Mention],
    department: Option<&Department>,
) -> Vec<TextPart> {
    if mentions.is_empty() {
        return vec![TextPart::Text(text.to_owned())];
    }
    let chars: Vec<_> = text.chars().collect();
    let mut parts = vec![];
    let mut start = 0;
    for m in mentions.iter().take(64) {
        if m.start < start
            || m.end.saturating_sub(m.start) < 2
            || m.end > chars.len()
            || chars[m.start] != '@'
        {
            continue;
        }
        if start < m.start {
            parts.push(TextPart::Text(chars[start..m.start].iter().collect()));
        }
        let name = match department {
            Some(d) if d.coordinator.id == m.actor_id && m.kind != "worker" => {
                if m.kind == "department" {
                    &d.name
                } else {
                    &d.coordinator.name
                }
            }
            _ => &m.name,
        };
        parts.push(TextPart::Mention {
            mention: Person {
                id: m.actor_id.to_string(),
                kind: m.kind.clone(),
                name: name.clone(),
            },
        });
        start = m.end;
    }
    if start < chars.len() {
        parts.push(TextPart::Text(chars[start..].iter().collect()))
    }
    parts
}
fn bubble(m: &model::Message) -> Message {
    Message {
        id: m.id.to_string(),
        at: m.created_at,
        from: person(&m.actor),
        body: body(m, None),
        initiated_by: m
            .initiated_by
            .as_ref()
            .filter(|a| a.id != m.actor.id)
            .map(person),
        ..Default::default()
    }
}
fn message(item: Message) -> TimelineItem {
    TimelineItem::Message(Box::new(item))
}
fn run_state(status: &str) -> &str {
    if status == "canceled" {
        "stopped"
    } else {
        status
    }
}
fn group(status: &str) -> &'static str {
    match status {
        "waiting_approval" | "in_review" | "failed" | "interrupted" | "unknown" | "succeeded" => {
            "needs_you"
        }
        "starting" | "running" | "waiting_machine" | "canceling" => "working",
        "done" | "canceled" => "done",
        _ => "next",
    }
}
fn reply(id: &str, label: &str, primary: bool) -> Reply {
    Reply {
        id: id.into(),
        label: label.into(),
        primary,
        ..Default::default()
    }
}
fn tr(ko: bool, en: &'static str, kr: &'static str) -> &'static str {
    if ko { kr } else { en }
}
pub fn priority_label(priority: &str, ko: bool) -> &'static str {
    match priority {
        "urgent" => tr(ko, "Urgent", "긴급"),
        "high" => tr(ko, "High", "높음"),
        "medium" => tr(ko, "Medium", "보통"),
        "low" => tr(ko, "Low", "낮음"),
        _ => tr(ko, "None", "없음"),
    }
}
pub fn status_label(status: &str, ko: bool) -> &'static str {
    let (en, kr) = match status {
        "open" => ("Open", "열림"),
        "in_progress" => ("In progress", "진행 중"),
        "in_review" => ("In review", "검토 중"),
        "done" => ("Done", "완료"),
        "canceled" => ("Canceled", "취소됨"),
        "queued" => ("Queued", "대기 중"),
        "starting" => ("Starting", "시작 중"),
        "running" => ("Running", "실행 중"),
        "waiting_approval" => ("Needs approval", "승인 필요"),
        "waiting_machine" => ("Waiting for the machine", "머신 응답 대기 중"),
        "canceling" => ("Stopping", "중지 중"),
        "succeeded" => ("Succeeded", "성공"),
        "failed" => ("Failed", "실패"),
        "stopped" => ("Stopped", "중지됨"),
        "interrupted" => ("Interrupted", "중단됨"),
        _ => ("Unknown", "상태 불명"),
    };
    tr(ko, en, kr)
}

/// Select the most recent eight uncached completed runs in thread order.
pub fn earlier_approvals(
    thread: &Thread,
    current: Option<&Run>,
    progress: &HashMap<Uuid, Progress>,
) -> Vec<Uuid> {
    let mut ids: Vec<_> = thread
        .attempts
        .items
        .iter()
        .rev()
        .filter(|r| {
            r.ended_at.is_some()
                && current.is_none_or(|now| now.id != r.id)
                && !progress.get(&r.id).is_some_and(Progress::keep_approvals)
        })
        .map(|r| r.id)
        .take(8)
        .collect();
    ids.reverse();
    ids
}

pub fn earlier(thread: &Thread, keys: &[&str], comments: bool, ko: bool) -> Vec<Earlier> {
    keys.iter()
        .filter_map(|&key| {
            let (cursor, len, label) = match key {
                "messages" => (
                    thread.messages.next_before,
                    thread.messages.items.len(),
                    if comments {
                        tr(ko, "Earlier comments", "이전 댓글")
                    } else {
                        tr(ko, "Earlier messages", "이전 메시지")
                    },
                ),
                "attempts" => (
                    thread.attempts.next_before,
                    thread.attempts.items.len(),
                    tr(ko, "Earlier runs", "이전 실행"),
                ),
                "activity" => (
                    thread.activity.next_before,
                    thread.activity.items.len(),
                    tr(ko, "Earlier activity", "이전 활동"),
                ),
                _ => return None,
            };
            cursor?;
            let on_load = len < THREAD_LIMIT;
            let suffix = if on_load {
                ""
            } else {
                tr(ko, " · Limit reached", " · 표시 한도 도달")
            };
            Some(Earlier {
                id: key.to_owned(),
                label: format!("{label}{suffix}"),
                busy: false,
                on_load,
            })
        })
        .collect()
}
impl Adapter<'_> {
    fn approval_page(&self, thread: &Thread, current: Option<&Run>) -> Option<Earlier> {
        if earlier_approvals(thread, current, self.progress).is_empty() {
            return None;
        }
        Some(Earlier {
            id: "approvals".into(),
            label: self.t("Earlier approvals", "이전 승인").into(),
            busy: false,
            on_load: true,
        })
    }
    fn t(&self, en: &'static str, ko: &'static str) -> &'static str {
        tr(self.ko, en, ko)
    }
    fn href(&self, path: impl std::fmt::Display) -> String {
        format!("#/{}/{path}", self.workspace)
    }
    fn issue_href(&self, d: Uuid, id: Uuid, quick: bool) -> String {
        if quick {
            self.href(format_args!("home/{d}/issue/{id}"))
        } else {
            self.href(format_args!("issue/{d}/{id}"))
        }
    }
    fn department(&self, id: Uuid) -> Option<&Department> {
        self.index.departments.iter().find(|d| d.id == id)
    }
    fn machine(&self, id: Uuid) -> Option<&str> {
        self.index
            .machines
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.status.as_str())
    }
    fn state_text(&self, status: &str, worker: Option<&Person>) -> String {
        let name = worker.map(|p| p.name.as_str()).unwrap_or_default();
        let ko = self.ko;
        match status {
            "in_review" => self.t("Ready for your review", "내가 보면 끝나요"),
            "succeeded" => self.t(
                "Work finished. Please check the result.",
                "작업을 마쳤어요. 확인해 주세요",
            ),
            "unknown" => self.t(
                "Work may still be running. Check the machine.",
                "아직 작업 중일 수 있어요. 머신을 확인해 주세요",
            ),
            "done" => self.t("Finished", "마무리했어요"),
            "waiting_approval" if !name.is_empty() => {
                return if ko {
                    format!("{name}님이 허용을 기다려요")
                } else {
                    format!("{name} is waiting for permission")
                };
            }
            "running" if !name.is_empty() => {
                return if ko {
                    format!("{name}님이 일하는 중")
                } else {
                    format!("{name} is working")
                };
            }
            "failed" if !name.is_empty() => {
                return if ko {
                    format!("{name}님이 막혀서 멈췄어요")
                } else {
                    format!("{name} got stuck and stopped")
                };
            }
            "interrupted" if !name.is_empty() => {
                return if ko {
                    format!("{name}님의 작업이 중단됐어요")
                } else {
                    format!("{name}’s work was interrupted")
                };
            }
            _ => status_label(status, ko),
        }
        .into()
    }
    fn item(&self, issue: &Issue, quick: bool, current: Option<Uuid>) -> IssueItem {
        let d = self.department(issue.department_id);
        let worker = issue.worker.as_ref().map(person);
        let status = self
            .index
            .issue_state(self.stale, &issue.status, issue.latest_run.as_ref());
        let state = match status {
            "waiting_approval"
                if !self.stale
                    && self
                        .index
                        .approvals
                        .iter()
                        .any(|a| a.matches_issue(issue) && a.kind == "command") =>
            {
                self.t("Wants to run a command", "명령 실행 요청").into()
            }
            "queued" if d.is_some_and(|d| d.active_runs >= u32::from(d.run_limit)) => self
                .t("Starts when a slot is free", "실행 자리가 나면 시작")
                .into(),
            "open" if issue.latest_run.is_none() => self.t("Not started", "시작 전").into(),
            _ => self.state_text(status, worker.as_ref()),
        };
        IssueItem {
            reference: IssueRef {
                id: issue.id.to_string(),
                number: issue.number as i64,
                title: issue.title.clone(),
                href: self.issue_href(issue.department_id, issue.id, quick),
            },
            department_id: issue.department_id.to_string(),
            department_name: d.map_or(&issue.department_name, |d| &d.name).clone(),
            worker,
            status: status.into(),
            group: group(status).into(),
            state,
            opened_by: person(
                d.filter(|d| d.coordinator.id == issue.opened_by.id)
                    .map_or(&issue.opened_by, |d| &d.coordinator),
            ),
            initiated_by: person(&issue.initiated_by),
            updated_at: issue.updated_at,
            current: current == Some(issue.id),
        }
    }
    pub fn group_issues(
        &self,
        department: Option<Uuid>,
        issue: Option<Uuid>,
        by_room: bool,
    ) -> (FrameProps, IssuesPageProps) {
        let items: Vec<_> = self
            .index
            .issues
            .iter()
            .map(|i| self.item(i, false, issue))
            .collect();
        let mut groups: Vec<IssueGroup> = vec![];
        if by_room {
            for item in &items {
                if let Some(group) = groups.iter_mut().find(|g| g.id == item.department_id) {
                    group.items.push(item.clone());
                } else {
                    groups.push(IssueGroup {
                        id: item.department_id.clone(),
                        label: item.department_name.clone(),
                        items: vec![item.clone()],
                    });
                }
            }
        } else {
            for (id, label) in [
                ("needs_you", self.t("Needs you", "확인 필요")),
                ("working", self.t("Working", "작업 중")),
                ("next", self.t("Next", "다음")),
                ("done", self.t("Done", "완료")),
            ] {
                groups.push(IssueGroup {
                    id: id.into(),
                    label: label.into(),
                    items: items.iter().filter(|i| i.group == id).cloned().collect(),
                });
            }
        }
        let indexed: HashSet<_> = self.index.issues.iter().map(|i| i.id).collect();
        let mut needs: HashMap<Uuid, Uuid> = self
            .index
            .issues
            .iter()
            .zip(&items)
            .filter(|(_, v)| v.group == "needs_you")
            .map(|(i, _)| (i.id, i.department_id))
            .collect();
        for a in &self.index.approvals {
            if a.decision.is_none()
                && a.awaiting_response()
                && a.issue_id.is_none_or(|id| !indexed.contains(&id))
            {
                needs.insert(a.issue_id.unwrap_or(a.id), a.department_id);
            }
        }
        let rooms = self
            .index
            .departments
            .iter()
            .map(|d| {
                let own = self
                    .index
                    .issues
                    .iter()
                    .zip(&items)
                    .filter(|(i, _)| i.department_id == d.id);
                let latest = own
                    .clone()
                    .rev()
                    .max_by_key(|(i, _)| i.updated_at)
                    .map(|(_, v)| v);
                RoomLinkItem {
                    id: d.id.to_string(),
                    name: d.name.clone(),
                    person: person(&d.coordinator),
                    href: self.href(format_args!("home/{}", d.id)),
                    current: Some(d.id) == department,
                    preview: latest.map(|i| i.state.clone()),
                    at: latest.map(|i| i.updated_at),
                    needs_you: needs.values().filter(|&&id| id == d.id).count(),
                    issues: own
                        .filter(|(_, v)| matches!(v.group.as_str(), "needs_you" | "working"))
                        .map(|(i, v)| {
                            let mut v = v.clone();
                            v.reference.href = self.issue_href(d.id, i.id, true);
                            v
                        })
                        .collect(),
                }
            })
            .collect();
        let partial = self.index.issues_partial || self.index.approvals_partial;
        (
            FrameProps {
                rooms,
                needs_you: needs.len(),
                needs_you_partial: partial,
                rooms_href: self.href("open"),
                issues_href: self.href("issues"),
                new_room_href: self.href("new"),
                ..Default::default()
            },
            IssuesPageProps {
                groups,
                group_by: if by_room { "room" } else { "state" }.into(),
                issues_partial: self.index.issues_partial,
                waiting_partial: partial,
                ..Default::default()
            },
        )
    }
    fn notices(&self, machine: Option<&str>, run: Option<&Run>) -> Vec<Notice> {
        let mut rows = vec![];
        if let Some(state @ ("offline" | "revoked")) = machine {
            rows.push(Notice {
                id: state.into(),
                text: if state == "offline" {
                    self.t("The machine is offline.", "머신이 오프라인이에요.")
                } else {
                    self.t("Machine access was revoked.", "머신 연결이 해제됐어요.")
                }
                .into(),
                link: Some(Link {
                    label: self.t("Machines", "머신").into(),
                    href: self.href("machines"),
                    current: false,
                }),
                action: None,
            });
        }
        if let Some(r) = run
            && self.progress.get(&r.id).is_some_and(|p| p.history_lost)
        {
            rows.push(Notice {
                id: r.id.to_string(),
                text: self
                    .t(
                        "The previous session couldn’t resume. A new one started.",
                        "이전 세션을 이어갈 수 없어 새로 시작했어요.",
                    )
                    .into(),
                ..Default::default()
            });
        }
        rows
    }
    fn live_text(&self, run: Option<&Run>) -> Option<String> {
        run.filter(|r| r.active()).map(|r| {
            self.state_text(
                self.index.issue_state(self.stale, "in_progress", Some(r)),
                Some(&person(&r.actor)),
            )
        })
    }
    fn missed(&self) -> &'static str {
        self.t(
            "Not delivered. Continue the work to pass it on.",
            "전달되지 않았습니다. 작업을 계속하면 함께 전달됩니다.",
        )
    }
}

impl Index {
    fn issue_state<'a>(&self, stale: bool, status: &'a str, run: Option<&'a Run>) -> &'a str {
        let Some(run) = run else { return status };
        match run.status.as_str() {
            "waiting_approval"
                if !stale
                    && !self.approvals_partial
                    && !self.approvals.iter().any(|a| a.run_id == run.id) =>
            {
                "waiting_machine"
            }
            "succeeded" | "failed" | "canceled" | "interrupted" if status != "in_progress" => {
                status
            }
            value => run_state(value),
        }
    }
}
