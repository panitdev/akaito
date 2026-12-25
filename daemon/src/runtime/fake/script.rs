use std::{fs::File, io::Read, os::unix::fs::OpenOptionsExt, path::Path, sync::Arc};

use akaito_protocol::{MAX_TEXT_CHARS, MAX_TITLE_CHARS, Outcome, Role};
use serde::Deserialize;
use serde_json::Value;

use super::Context;
use crate::{Error, Result};

const SCRIPT_BYTES: usize = 256 * 1024;
const MAX_MS: u64 = 300_000;

#[derive(Clone)]
pub struct Config(Arc<Script>);

type Turns = Vec<Vec<Step>>;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Script {
    coordinator: Turns,
    worker: Turns,
    continued_coordinator: Turns,
    continued_worker: Turns,
    cancel_delay_ms: u64,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            coordinator: vec![],
            worker: vec![],
            continued_coordinator: vec![],
            continued_worker: vec![],
            cancel_delay_ms: 500,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Step {
    Text {
        text: String,
    },
    Echo {},
    Delay {
        ms: u64,
    },
    Progress {
        summary: String,
        update: String,
        result: String,
    },
    Usage {
        input_tokens: i64,
        output_tokens: i64,
    },
    Approval {
        summary: String,
        timeout_ms: i64,
    },
    CreateIssue {
        title: String,
        body: String,
    },
    StartIssue {},
    ReadIssue {},
    Comment {
        body: String,
    },
    RequestReview {},
    Finish {
        outcome: Outcome,
        result: String,
    },
}

impl Config {
    /// Read a local fixture once at daemon startup. Never from a Start job.
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let Some(path) = path else {
            return Ok(Self(Arc::new(Script::default())));
        };
        let file = File::options()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::InvalidData);
        }
        let mut bytes = Vec::new();
        file.take(SCRIPT_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > SCRIPT_BYTES {
            return Err(Error::InvalidData);
        }
        // Require objects, string tags and scalar arguments before serde can
        // interpret positional structs, nested enum tags or variant indices.
        // Decode from the original bytes below to reject duplicate fields.
        let raw: serde_json::Map<String, Value> = serde_json::from_slice(&bytes)?;
        for (key, value) in raw {
            if key == "cancel_delay_ms" {
                continue;
            }
            let turns = value.as_array().ok_or(Error::InvalidData)?;
            if !(1..=16).contains(&turns.len()) {
                return Err(Error::InvalidData);
            }
            for turn in turns {
                let steps = turn.as_array().ok_or(Error::InvalidData)?;
                if !(1..=128).contains(&steps.len())
                    || steps.iter().any(|step| {
                        let Some(fields) = step.as_object() else {
                            return true;
                        };
                        !step["type"].is_string()
                            || fields.get("outcome").is_some_and(|v| !v.is_string())
                            || fields.values().any(|v| v.is_array() || v.is_object())
                    })
                {
                    return Err(Error::InvalidData);
                }
            }
        }
        let script: Script = serde_json::from_slice(&bytes)?;
        if script.cancel_delay_ms > MAX_MS
            || !valid(&script.coordinator, Role::Coordinator)
            || !valid(&script.worker, Role::Worker)
            || !valid(&script.continued_coordinator, Role::Coordinator)
            || !valid(&script.continued_worker, Role::Worker)
        {
            return Err(Error::InvalidData);
        }
        Ok(Self(Arc::new(script)))
    }

    pub(super) fn turns(&self, context: &Context) -> &[Vec<Step>] {
        let (initial, continued) = match context.start().role {
            Role::Coordinator => (&self.0.coordinator, &self.0.continued_coordinator),
            Role::Worker => (&self.0.worker, &self.0.continued_worker),
        };
        if context.previously_used() && !continued.is_empty() {
            continued
        } else {
            initial
        }
    }

    pub(super) fn cancel_delay_ms(&self) -> u64 {
        self.0.cancel_delay_ms
    }
}

pub(super) fn valid_text(value: &str) -> bool {
    !value.contains(|c: char| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
}

fn bounded(value: &str) -> bool {
    valid_text(value) && value.chars().count() <= MAX_TEXT_CHARS
}

fn summary(value: &str) -> bool {
    !value.trim().is_empty() && bounded(value)
}

fn valid(turns: &Turns, role: Role) -> bool {
    let mut creates = 0;
    for (n, turn) in turns.iter().enumerate() {
        let mut created = false;
        for (i, step) in turn.iter().enumerate() {
            if matches!(step, Step::Finish { .. }) != (i + 1 == turn.len()) {
                return false;
            }
            let ok = match step {
                Step::Text { text } => !text.is_empty() && valid_text(text),
                Step::Echo {} => true,
                Step::Delay { ms } => (1..=MAX_MS).contains(ms),
                Step::Progress {
                    summary: start,
                    update,
                    result,
                } => summary(start) && summary(update) && summary(result),
                Step::Usage {
                    input_tokens,
                    output_tokens,
                } => *input_tokens >= 0 && *output_tokens >= 0,
                Step::Approval {
                    summary: text,
                    timeout_ms,
                } => summary(text) && (1..=1_800_000).contains(timeout_ms),
                Step::CreateIssue { title, body } => {
                    creates += 1;
                    created = true;
                    role == Role::Coordinator
                        && creates <= 5
                        && !title.trim().is_empty()
                        && title.chars().count() <= MAX_TITLE_CHARS
                        && !title.contains(char::is_control)
                        && !title.contains(['\u{2028}', '\u{2029}'])
                        && bounded(body)
                }
                Step::StartIssue {} => std::mem::take(&mut created),
                Step::ReadIssue {} | Step::RequestReview {} => role == Role::Worker,
                Step::Comment { body } => role == Role::Worker && summary(body),
                Step::Finish { outcome, result } => {
                    (*outcome == Outcome::Succeeded
                        || (*outcome == Outcome::Failed && n + 1 == turns.len()))
                        && bounded(result)
                }
            };
            if !ok {
                return false;
            }
        }
    }
    true
}

pub(super) fn demo(role: Role) -> Vec<Step> {
    let mut steps = vec![Step::Delay { ms: 300 }];
    let (first, second) = match role {
        Role::Coordinator => ("I received your message. ", "메시지를 받았습니다."),
        Role::Worker => {
            steps.push(Step::Progress {
                summary: "Simulating work · 작업 시뮬레이션 시작".into(),
                update: "Checking the sample task · 예시 작업 확인 중".into(),
                result: "Simulation complete · 시뮬레이션 완료".into(),
            });
            steps.push(Step::Delay { ms: 1_500 });
            (
                "Demo complete. No files changed. ",
                "예시 작업을 마쳤습니다. 변경한 파일은 없습니다.",
            )
        }
    };
    steps.extend([
        Step::Text { text: first.into() },
        Step::Delay { ms: 450 },
        Step::Text {
            text: second.into(),
        },
        Step::Delay { ms: 300 },
        Step::Finish {
            outcome: Outcome::Succeeded,
            result: format!("{first}{second}"),
        },
    ]);
    steps
}
