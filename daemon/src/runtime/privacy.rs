//! Only public agent text and reviewable actions cross the daemon link.
//! Buffer the unfinished word across deltas so a split path or capability
//! cannot leak as a pair of individually harmless-looking fragments.
use akaito_protocol::MAX_FRAME_BYTES;

use super::Error;

const PRIVATE: &str = "[private · 비공개]";

#[derive(Default)]
pub(super) struct Filter {
    pending: String,
    field: Field,
}

fn hidden(word: &str) -> bool {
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
            "access_token",
            "refresh_token",
            "client_secret",
            "authorization",
            "password",
            "ghp_",
            "github_pat_",
        ]
        .iter()
        .any(|marker| word.contains(marker))
}

pub(super) fn unsafe_char(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        || matches!(c,'\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

// A bare "token" may be ordinary prose or an identifier. Wait for an
// assignment before hiding a value, even if the separator is a later word.
#[derive(Default)]
enum Field {
    #[default]
    None,
    Key,
    Value,
    Quoted(char),
}

fn credential_key(prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches(['"', '\'', '`', '\\']);
    [
        "token",
        "secret",
        "password",
        "api_key",
        "api-key",
        "apikey",
        "authorization",
        "bearer",
        "basic",
    ]
    .iter()
    .any(|name| prefix.ends_with(name))
}

fn closes(word: &str, quote: char) -> bool {
    let mut escaped = false;
    for c in word.chars() {
        if !escaped && c == quote {
            return true;
        }
        escaped = !escaped && c == '\\';
    }
    false
}

impl Field {
    fn value(value: &str) -> Self {
        if matches!(value, "" | "bearer" | "basic") {
            return Self::Value;
        }
        if let Some(q @ ('"' | '\'' | '`')) = value.chars().next()
            && !closes(&value[1..], q)
        {
            return Self::Quoted(q);
        }
        // A compact object may end this word with the next key, with
        // whitespace before its colon.
        if credential_key(value) {
            Self::Key
        } else {
            Self::None
        }
    }

    fn redact(&mut self, word: &str) -> bool {
        if let Self::Quoted(q) = *self
            && !closes(word, q)
        {
            return true;
        }
        // The last field can still need a value in compact or nested JSON.
        for (i, _) in word.rmatch_indices([':', '=']) {
            let value = &word[i + 1..];
            if !value.starts_with([':', '=', '>'])
                && ((i == 0 && matches!(self, Self::Key)) || credential_key(&word[..i]))
            {
                *self = Self::value(value);
                return true;
            }
        }
        if matches!(self, Self::Value) {
            *self = Self::value(word.trim_start_matches([':', '=']));
            return true;
        }
        let key = word.trim_matches(['"', '\'', ',']);
        if matches!(
            key,
            "basic"
                | "bearer"
                | "secret"
                | "password"
                | "api_key"
                | "api-key"
                | "access_token"
                | "refresh_token"
                | "client_secret"
                | "openai_api_key"
                | "akaito_mcp_secret"
        ) || (key.starts_with("--") && credential_key(key))
        {
            *self = Self::Value;
            return true;
        }
        let quoted = matches!(self, Self::Quoted(_));
        *self = if credential_key(word) {
            Self::Key
        } else {
            Self::None
        };
        quoted
    }
}

impl Filter {
    fn flush(&mut self, output: &mut String) {
        if self.pending.is_empty() {
            return;
        }
        let word = self.pending.to_ascii_lowercase();
        if self.field.redact(&word) || hidden(&word) {
            output.push_str(PRIVATE);
        } else {
            output.push_str(&self.pending);
        }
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
                    return Err(Error::Disconnected {
                        proven_stopped: false,
                    });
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

pub(super) fn safe(text: &str) -> bool {
    public(text).is_ok_and(|filtered| filtered == text)
}
