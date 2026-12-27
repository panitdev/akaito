use akaito_protocol::{MAX_TEXT_CHARS, RuntimeEvent};

use super::{Context, Error, LOST};
pub(super) use crate::runtime::privacy::{Filter, public};
use crate::runtime::privacy::{safe, unsafe_char};

// Never permit an action that would be truncated, redacted or misleading
// when displayed to its human reviewer.
pub(super) fn reviewable(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= MAX_TEXT_CHARS
        && !text.contains(|c: char| {
            c.is_control() || unsafe_char(c) || matches!(c, '\u{2028}' | '\u{2029}')
        })
        && safe(text)
}

pub(super) async fn stream(context: &Context, mut text: &str) -> Result<(), Error> {
    while !text.is_empty() {
        let end = text
            .char_indices()
            .nth(MAX_TEXT_CHARS)
            .map_or(text.len(), |(i, _)| i);
        context
            .emit(RuntimeEvent::TextDelta {
                text: text[..end].into(),
            })
            .await?;
        text = &text[end..];
    }
    Ok(())
}

pub(super) fn id(value: &serde_json::Value) -> Result<&str, Error> {
    value
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 256
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':'))
                && safe(s)
        })
        .ok_or(LOST)
}
