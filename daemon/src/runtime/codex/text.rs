//! Only public agent text and reviewable actions cross the daemon link.
//! Buffer the unfinished word across deltas so a split path or capability
//! cannot leak as a pair of individually harmless-looking fragments.
use akaito_protocol::{MAX_FRAME_BYTES, MAX_TEXT_CHARS, RuntimeEvent};

use super::{Context, Error, LOST};

const PRIVATE: &str = "[private · 비공개]";

#[derive(Default)]
pub(super) struct Filter {
    pending: String,
    hide_next: bool,
}

fn hidden(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    // Relay capabilities are 64 hex digits. Do not depend on their position
    // in a word (e.g. a quoted value or diagnostic with a prefix).
    let mut digits = 0;
    for byte in word.bytes() {
        digits = if byte.is_ascii_hexdigit() {
            digits + 1
        } else {
            0
        };
        if digits == 64 {
            return true;
        }
    }
    word.match_indices("sk-")
        .any(|(index, _)| index == 0 || !word.as_bytes()[index - 1].is_ascii_alphanumeric())
        || word.starts_with('/')
        || word.contains('\\')
        || [
            "~/",
            "=/",
            ":/",
            "(/",
            "'/",
            "\"/",
            "`/",
            "[/",
            "</",
            "/home/",
            "/tmp/",
            "/users/",
            "/private/",
            "/var/",
            "/root/",
            "/etc/",
            "akaito_mcp_",
            "openai_api_key",
            "authorization",
            "password",
            "secret=",
            "secret:",
            "token=",
            "token:",
            "api_key=",
            "api-key=",
            "ghp_",
            "github_pat_",
        ]
        .iter()
        .any(|marker| word.contains(marker))
}

fn unsafe_char(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        || matches!(c,'\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl Filter {
    fn flush(&mut self, output: &mut String) {
        if self.pending.is_empty() {
            return;
        }
        let key = self
            .pending
            .trim_matches(['\'', '"', ':', '=', ','])
            .to_ascii_lowercase();
        let credential = matches!(
            key.as_str(),
            "bearer"
                | "basic"
                | "secret"
                | "password"
                | "token"
                | "api_key"
                | "--password"
                | "--token"
                | "--api-key"
                | "openai_api_key"
                | "akaito_mcp_secret"
        );
        if self.hide_next || credential || hidden(&self.pending) {
            output.push_str(PRIVATE);
        } else {
            output.push_str(&self.pending);
        }
        self.hide_next = credential || (self.hide_next && key.is_empty());
        self.pending.clear();
    }

    pub fn push(&mut self, text: &str, end: bool) -> Result<String, Error> {
        let mut output = String::new();
        for c in text.chars() {
            if c.is_whitespace() {
                self.flush(&mut output);
                output.push(if unsafe_char(c) { ' ' } else { c });
            } else {
                self.pending.push(if unsafe_char(c) {
                    char::REPLACEMENT_CHARACTER
                } else {
                    c
                });
                if self.pending.len() > MAX_FRAME_BYTES {
                    return Err(LOST);
                }
            }
        }
        if end {
            self.flush(&mut output);
        }
        Ok(output)
    }
}

pub(super) fn public(text: &str) -> Result<String, Error> {
    Filter::default().push(text, true)
}

// Never permit an action that would be truncated, redacted or misleading
// when displayed to its human reviewer.
pub(super) fn reviewable(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= MAX_TEXT_CHARS
        && !text.contains(|c: char| {
            c.is_control() || unsafe_char(c) || matches!(c, '\u{2028}' | '\u{2029}')
        })
        && public(text).is_ok_and(|safe| safe == text)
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
                && !hidden(s)
        })
        .ok_or(LOST)
}
