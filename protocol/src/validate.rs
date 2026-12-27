use serde::de::IgnoredAny;

use crate::{
    ActorKind, Client, InputMode, Job, MAX_NAME_CHARS, MAX_NATIVE_CHARS, MAX_RECENT,
    MAX_TEXT_CHARS, MAX_TITLE_CHARS, MAX_TOOL_BYTES, MAX_TOOL_REPLY_BYTES, PAGE_SIZE,
    RecentMessage, Role, RuntimeEvent, Server, Start, WireError,
};

fn require(condition: bool) -> Result<(), WireError> {
    condition.then_some(()).ok_or(WireError::InvalidInput)
}

fn limit(size: usize, maximum: usize) -> Result<(), WireError> {
    (size <= maximum).then_some(()).ok_or(WireError::TooLarge)
}

fn line(value: &str, maximum: usize) -> Result<(), WireError> {
    limit(value.chars().count(), maximum)?;
    require(!value.trim().is_empty() && !value.contains(char::is_control))
}

fn invalid_control(c: char) -> bool {
    c.is_control() && !matches!(c, '\t' | '\n' | '\r')
}

fn bounded_text(value: &str, maximum: usize) -> Result<(), WireError> {
    limit(value.chars().count(), maximum)?;
    require(!value.contains(invalid_control))
}

fn text(value: &str) -> Result<(), WireError> {
    bounded_text(value, MAX_TEXT_CHARS)
}

/// Prepare a result or terminal reason before journaling. Keep one extra
/// scalar so the server can distinguish a clipped result from a literal
/// trailing ellipsis when resolving mentions.
pub fn terminal_text(value: &str) -> String {
    value
        .chars()
        .take(MAX_TEXT_CHARS + 1)
        .map(|c| {
            if invalid_control(c) {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect()
}

fn valid_cursor(cursor: i64, turn_continues: bool) -> bool {
    cursor > 0 || (cursor == 0 && !turn_continues)
}

fn tool_json(value: &str, maximum: usize) -> Result<(), WireError> {
    limit(value.len(), maximum)?;
    require(
        value.trim_start().starts_with('{') && serde_json::from_str::<IgnoredAny>(value).is_ok(),
    )
}

fn distinct<T, K: PartialEq>(
    items: &[T],
    maximum: usize,
    key: impl Fn(&T) -> K,
) -> Result<(), WireError> {
    limit(items.len(), maximum)?;
    for (i, item) in items.iter().enumerate() {
        require(!items[..i].iter().any(|other| key(item) == key(other)))?;
    }
    Ok(())
}

impl Client {
    pub fn validate(&self) -> Result<(), WireError> {
        match self {
            Self::Pair { code, name } => {
                line(code, 64)?;
                line(name, MAX_NAME_CHARS)
            }
            Self::Login { runtimes, .. } => distinct(runtimes, 3, |r| *r),
            Self::Register {
                name,
                default_branch,
                ..
            } => {
                line(name, MAX_NAME_CHARS)?;
                if let Some(branch) = default_branch {
                    line(branch, MAX_NATIVE_CHARS)?;
                }
                Ok(())
            }
            Self::Sync { local, .. } => {
                distinct(local, PAGE_SIZE, |item| item.run_id)?;
                require(
                    local
                        .iter()
                        .all(|item| (0..=item.through).contains(&item.acked)),
                )
            }
            Self::Poll { can_steer, .. } => distinct(can_steer, PAGE_SIZE, |id| *id),
            Self::Tool { payload, .. } => tool_json(payload, MAX_TOOL_BYTES),
            Self::Event { seq, event, .. } => {
                require(*seq > 0)?;
                event.validate()
            }
            Self::Lost { .. }
            | Self::StartAck { .. }
            | Self::StopAck { .. }
            | Self::InputAck { .. }
            | Self::ResponseAck { .. } => Ok(()),
        }
    }
}

impl Server {
    pub fn validate(&self) -> Result<(), WireError> {
        match self {
            Self::Synced { runs, .. } => {
                distinct(runs, PAGE_SIZE * 2, |item| item.run_id)?;
                require(
                    runs.iter()
                        .all(|item| valid_cursor(item.cursor, item.turn_continues)),
                )
            }
            Self::Work { job } => match job {
                Job::Start(start) => start.validate(),
                Job::Input {
                    mode,
                    body,
                    notices,
                    ..
                } => {
                    text(body)?;
                    require(!body.trim().is_empty())?;
                    require(notices.is_empty() || *mode == InputMode::Prompt)?;
                    recent(notices)?;
                    require(
                        notices
                            .iter()
                            .all(|notice| notice.role == ActorKind::System),
                    )
                }
                Job::Idle {} | Job::Stop { .. } | Job::Respond { .. } => Ok(()),
            },
            Self::ToolReply { json } => tool_json(json, MAX_TOOL_REPLY_BYTES),
            Self::EventAck {
                cursor,
                turn_continues,
                ..
            } => require(valid_cursor(*cursor, *turn_continues)),
            Self::Paired { .. }
            | Self::Welcome { .. }
            | Self::Ack {}
            | Self::Launch { .. }
            | Self::Error { .. } => Ok(()),
        }
    }
}

fn recent(messages: &[RecentMessage]) -> Result<(), WireError> {
    limit(messages.len(), MAX_RECENT)?;
    for message in messages {
        line(&message.name, MAX_NAME_CHARS)?;
        text(&message.text)?;
    }
    Ok(())
}

impl Start {
    pub fn validate(&self) -> Result<(), WireError> {
        line(&self.department_name, MAX_NAME_CHARS)?;
        line(&self.actor_name, MAX_NAME_CHARS)?;
        require(self.issue.is_some() == (self.role == Role::Worker))?;
        if let Some(issue) = &self.issue {
            require(issue.number > 0)?;
            line(&issue.title, MAX_TITLE_CHARS)?;
            require(!issue.title.contains(['\u{2028}', '\u{2029}']))?;
            text(&issue.body)?;
        }
        text(&self.prompt)?;
        recent(&self.recent)?;
        if let Some(last) = &self.last_result {
            text(last)?;
        }
        Ok(())
    }
}

impl RuntimeEvent {
    pub fn validate(&self) -> Result<(), WireError> {
        match self {
            Self::TurnStarted {
                native_ref,
                checkout,
                ..
            } => {
                if let Some(reference) = native_ref {
                    line(reference, MAX_NATIVE_CHARS)?;
                }
                if let Some(checkout) = checkout {
                    line(&checkout.branch, MAX_NATIVE_CHARS)?;
                    line(&checkout.base_revision, MAX_NATIVE_CHARS)?;
                }
                Ok(())
            }
            Self::TextDelta { text: delta } => text(delta),
            Self::ToolStarted {
                native_id,
                name,
                summary,
            } => {
                line(name, MAX_NAME_CHARS)?;
                line(native_id, MAX_NATIVE_CHARS)?;
                text(summary)
            }
            Self::ToolUpdated { native_id, summary }
            | Self::ToolFinished { native_id, summary } => {
                line(native_id, MAX_NATIVE_CHARS)?;
                text(summary)
            }
            Self::RequestPending {
                native_id,
                kind,
                summary,
                expires_at,
                ..
            } => {
                line(native_id, MAX_NATIVE_CHARS)?;
                line(kind, MAX_NAME_CHARS)?;
                text(summary)?;
                require(!summary.trim().is_empty() && *expires_at > 0)
            }
            Self::RequestWithdrawn { approval_id } => require(!approval_id.is_nil()),
            Self::Usage {
                input_tokens,
                output_tokens,
            } => require(*input_tokens >= 0 && *output_tokens >= 0),
            Self::TurnFinished {
                native_stop_reason,
                result,
                ..
            } => {
                if let Some(reason) = native_stop_reason {
                    bounded_text(reason, MAX_TEXT_CHARS + 1)?;
                }
                bounded_text(result, MAX_TEXT_CHARS + 1)
            }
            Self::RuntimeDisconnected { reason, .. } => bounded_text(reason, MAX_TEXT_CHARS + 1),
        }
    }
}
