use super::*;
use icu_normalizer::ComposingNormalizer;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

fn key(value: &str) -> String {
    ComposingNormalizer::new_nfkc()
        .normalize(value)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// The same token boundaries as issue-composer.ts. Rust regex has no lookahead,
// so leave trailing separators outside the match and test the suffix separately.
fn mentioned(text: &str) -> HashSet<String> {
    static EMAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""(?:[^"\\\r\n]|\\.)*"@"#).unwrap());
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:^|[\s,;，、；،؛(\[{<“‘「『【（《]|(?:^|\s)["'])@(?:"((?:[^"\\\r\n]|\\["\\])*)"|([\p{L}\p{M}\p{N}\u200c\u200d]+))"#).unwrap()
    });
    static END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^(?:["'>…\p{Terminal_Punctuation}\p{Pe}\p{Pf}]*(?:\s|$)|[,;，、；،؛]@)"#)
            .unwrap()
    });
    let prose = EMAIL.replace_all(text, "_@");
    TOKEN
        .captures_iter(&prose)
        .filter_map(|m| {
            if !END.is_match(&prose[m.get(0).unwrap().end()..]) {
                return None;
            }
            let candidate = if let Some(bare) = m.get(2) {
                bare.as_str().to_owned()
            } else {
                m[1].replace("\\\"", "\"").replace("\\\\", "\\")
            };
            Some(key(&candidate))
        })
        .collect()
}

fn recipients<'a>(
    names: &HashSet<String>,
    coordinator: &'a str,
    department: &str,
    workers: impl Iterator<Item = &'a str>,
) -> String {
    let mut to: Vec<_> = workers.filter(|name| names.contains(&key(name))).collect();
    if to.is_empty() || names.contains(&key(coordinator)) || names.contains(&key(department)) {
        to.insert(0, coordinator);
    }
    to.join(", ")
}
fn length_problem(draft: &str, ko: bool) -> Option<String> {
    (draft.chars().count() > 16384).then(|| {
        tr(
            ko,
            "Shorten your message to 16,384 characters.",
            "메시지를 16,384자 이내로 줄여 주세요.",
        )
        .to_string()
    })
}
impl Adapter<'_> {
    fn issue_machine(&self, issue: &Issue) -> Option<&str> {
        self.details
            .get(&issue.id)
            .map(|d| &d.repository)
            .or_else(|| self.department(issue.department_id).map(|d| &d.repository))
            .and_then(|r| self.machine(r.daemon_id))
    }
    pub fn hold(&self, issue: &Issue) -> bool {
        self.issue_machine(issue) == Some("revoked")
            || issue
                .latest_run
                .as_ref()
                .is_some_and(|r| matches!(r.status.as_str(), "canceling" | "unknown"))
    }
    fn hint(&self, issue: &Issue) -> String {
        let ko = self.ko;
        let name = issue.worker.as_ref().map_or("", |w| w.name.as_str());
        if self.issue_machine(issue) == Some("offline") {
            return self
                .t(
                    "Messages queue until the machine reconnects.",
                    "머신이 다시 연결될 때까지 메시지는 대기합니다.",
                )
                .into();
        }
        let Some(run) = issue.latest_run.as_ref().filter(|r| r.ended_at.is_none()) else {
            if name.is_empty() {
                return self
                    .t(
                        "Sending starts work with a new worker.",
                        "보내면 새 작업자가 작업을 시작합니다.",
                    )
                    .into();
            }
            return if ko {
                format!("{name}님에게 보내면 작업을 계속합니다.")
            } else {
                format!("Send to {name} to continue.")
            };
        };
        if run.status == "waiting_approval" {
            return self
                .t(
                    "Messages queue until work resumes.",
                    "작업이 재개될 때까지 메시지는 대기합니다.",
                )
                .into();
        }
        if matches!(run.status.as_str(), "queued" | "starting") {
            return if ko {
                format!("{name}님이 작업을 시작할 때까지 메시지는 대기합니다.")
            } else {
                format!("Messages queue until {name} starts.")
            };
        }
        match self.progress.get(&run.id).and_then(|p| p.can_steer) {
            Some(true) => {
                if ko {
                    format!("{name}님에게 바로 전달할 수 있습니다.")
                } else {
                    format!("{name} can receive this right away.")
                }
            }
            Some(false) => {
                if ko {
                    format!("{name}님의 현재 턴이 끝나면 전달을 시도합니다.")
                } else {
                    format!("This will queue for {name}’s next turn.")
                }
            }
            None => {
                if ko {
                    format!("{name}님에게 전달할 때까지 메시지는 대기합니다.")
                } else {
                    format!("This will queue for {name}.")
                }
            }
        }
    }
    pub fn issue_composer(
        &self,
        issue: &Issue,
        stream: Stream,
        draft: &str,
        held: bool,
        retry: Option<&str>,
    ) -> (ComposerProps, Value) {
        let hold = self.hold(issue);
        let worker = issue.worker.as_ref();
        let problem = length_problem(draft, self.ko);
        let log = stream == Stream::Log;
        let retry_note = problem.is_none() && retry == Some("thread_comment");
        let retry_work = problem.is_none() && retry == Some("comment");
        let note = retry_note || !retry_work && (held || hold);
        let department = self.department(issue.department_id);
        let blocked = problem.is_some() || hold && retry_work;
        let mut mentions = vec![];
        if !hold {
            if let Some(d) = department {
                mentions.push(person(&d.coordinator))
            }
            if department.is_none_or(|d| d.coordinator.name != issue.department_name) {
                mentions.push(Person {
                    id: issue.department_id.to_string(),
                    name: issue.department_name.clone(),
                    kind: "department".into(),
                })
            }
            if let Some(worker) = worker {
                mentions.push(person(worker))
            }
        }
        let hint = if hold || held || retry_note {
            Some(self.t("This comment won’t start work or be delivered now. Later runs may see it in the history.","이 댓글은 작업을 시작하거나 바로 전달되지 않습니다. 이후 실행에서 기록을 볼 수 있습니다.").into())
        } else if log {
            Some(self.hint(issue))
        } else {
            department.map(|d| {
                let names = mentioned(draft);
                let to = recipients(
                    &names,
                    &d.coordinator.name,
                    &issue.department_name,
                    worker.into_iter().map(|w| w.name.as_str()),
                );
                let mut hint = if self.ko {
                    format!("{to}에게 전달됩니다.")
                } else {
                    format!("To {to}.")
                };
                if let Some(w) = worker
                    && !names.contains(&key(&w.name))
                {
                    let name = &w.name;
                    if self.ko {
                        hint.push_str(&format!(" 작업자에게 보내려면 @{name}님을 멘션하세요."));
                    } else {
                        hint.push_str(&format!(" Mention @{name} to reach the worker."));
                    }
                }
                hint
            })
        };
        let props = ComposerProps {
            draft: draft.into(),
            to: if log { worker.map(person) } else { None },
            mentions,
            state: if blocked { "blocked" } else { "ready" }.into(),
            problem,
            note: hint,
            ..Default::default()
        };
        (
            props,
            json!({"issue_id":issue.id,"stream":stream.key(),"body":draft,"action":if note{"thread_comment"}else{"comment"}}),
        )
    }
    pub fn room_composer(&self, home: &Home, draft: &str) -> (ComposerProps, Value) {
        let d = &home.department;
        let active = home
            .thread
            .attempts
            .items
            .iter()
            .find(|r| r.active() || r.status == "unknown");
        let problem = length_problem(draft, self.ko);
        let blocked = active.is_some_and(|r| matches!(r.status.as_str(), "unknown" | "canceling"))
            || (self.machine(d.repository.daemon_id) == Some("revoked")
                && d.coordinator_config.is_none()
                && active.is_none());
        let props = ComposerProps {
            on_stop: active.is_some() && !blocked,
            state: if blocked || problem.is_some() {
                "blocked"
            } else {
                "ready"
            }
            .into(),
            problem,
            ..self.room_recipients(d, draft)
        };
        (
            props,
            json!({"action":"chat","department_id":d.id,"body":draft}),
        )
    }

    pub fn room_recipients(&self, d: &Department, draft: &str) -> ComposerProps {
        let to = person(&d.coordinator);
        let mut members = vec![to.clone()];
        members.extend(
            self.index
                .issues
                .iter()
                .filter(|i| i.department_id == d.id)
                .filter_map(|i| i.worker.as_ref().map(person)),
        );
        let names = recipients(
            &mentioned(draft),
            &to.name,
            &d.name,
            members.iter().skip(1).map(|p| p.name.as_str()),
        );
        let note = match (self.ko, names == to.name) {
            (true, true) => format!("{names} · 코디네이터에게 전달"),
            (true, false) => format!("{names}에게 전달"),
            (false, true) => format!("To {names} · coordinator"),
            (false, false) => format!("To {names}"),
        };
        ComposerProps {
            draft: draft.into(),
            to: Some(to),
            mentions: members.clone(),
            recipients: members,
            note: Some(note),
            state: "blocked".into(),
            ..Default::default()
        }
    }
}

#[test]
fn worker_tokens_require_exact_boundaries() {
    for text in [
        "@TanSY",
        "Hi, @Ｔａｎｓｙ!",
        "@Else,@Tansy",
        "‘@Tansy’",
        "@\"Tansy\"",
    ] {
        assert!(mentioned(text).contains(&key("Tansy")), "{text}")
    }
    for text in [
        "@Tansy.else",
        "@Tansy123",
        "me@Tansy",
        "\"@Tansy\"@test.invalid",
    ] {
        assert!(!mentioned(text).contains(&key("Tansy")), "{text}")
    }
    assert!(mentioned("@\"김 작업자\"。").contains(&key("김 작업자")));
}
