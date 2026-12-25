use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{GeneralCategory, GeneralCategoryGroup, TerminalPunctuation},
};
use sqlx::{QueryBuilder, Row, SqliteConnection};

use super::{ActorKind, ErrorCode, Scope, name_key};
use crate::product::views::{MentionKind, MessageKind};

const MAX_MENTIONS: usize = 64;
const MAX_SCALARS: usize = 16_384;

impl Scope {
    /// Resolve the original comment once, in its author's transaction. Only
    /// the caller can decide whether to use this signal to start an idle issue.
    pub async fn store_mentions(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
        message_id: &str,
        body: &str,
    ) -> Result<bool, ErrorCode> {
        if self
            .department_id
            .as_deref()
            .is_some_and(|id| id != department_id)
            || self
                .issue_id
                .as_deref()
                .is_some_and(|id| Some(id) != issue_id)
        {
            return Err(ErrorCode::NotFound);
        }
        if body.chars().nth(MAX_SCALARS).is_some() {
            return Err(ErrorCode::InvalidInput);
        }
        sqlx::query(
            "SELECT 1 FROM message m JOIN conversation c
               ON c.workspace_id = m.workspace_id AND c.id = m.conversation_id
             WHERE m.workspace_id = ? AND m.id = ? AND m.actor_id = ? AND m.run_id IS ?
               AND m.kind = 'comment' AND m.body = ? AND c.department_id = ? AND c.issue_id IS ?",
        )
        .bind(&self.workspace_id)
        .bind(message_id)
        .bind(&self.actor_id)
        .bind(&self.run_id)
        .bind(body)
        .bind(department_id)
        .bind(issue_id)
        .fetch_one(&mut *self.tx)
        .await?;
        let found = resolve(
            &mut self.tx,
            &self.workspace_id,
            message_id,
            body,
            MessageKind::Comment,
            false,
        )
        .await?;
        Ok(found && self.kind == ActorKind::Human && issue_id.is_some())
    }
}

/// Use inside the server's terminal-result transaction. The runtime cannot
/// prevent completion with a long message or too many mentions. Excess text
/// remains in the original message without mention formatting.
pub async fn store_result_mentions(
    db: &mut SqliteConnection,
    workspace_id: &str,
    message_id: &str,
    truncated: bool,
) -> Result<(), ErrorCode> {
    let body: String = sqlx::query_scalar(
        "SELECT substr(body, 1, ?) FROM message
         WHERE workspace_id = ? AND id = ? AND kind = 'result'",
    )
    .bind(MAX_SCALARS as i64 + 1)
    .bind(workspace_id)
    .bind(message_id)
    .fetch_one(&mut *db)
    .await?;
    resolve(
        db,
        workspace_id,
        message_id,
        &body,
        MessageKind::Result,
        truncated,
    )
    .await?;
    Ok(())
}

async fn resolve(
    db: &mut SqliteConnection,
    workspace_id: &str,
    message_id: &str,
    body: &str,
    message_kind: MessageKind,
    truncated: bool,
) -> Result<bool, ErrorCode> {
    if !body.contains('@') {
        return Ok(false);
    }
    let row = sqlx::query(
        "SELECT d.name_key AS department, a.id AS coordinator_id, a.name_key AS coordinator,
                w.id AS worker_id, w.name_key AS worker
         FROM message m
         JOIN conversation c ON c.workspace_id = m.workspace_id AND c.id = m.conversation_id
         JOIN department d ON d.workspace_id = c.workspace_id AND d.id = c.department_id
         JOIN actor a ON a.workspace_id = d.workspace_id AND a.id = d.coordinator_id
         LEFT JOIN actor w ON w.workspace_id = c.workspace_id AND w.department_id = c.department_id
           AND w.issue_id = c.issue_id AND w.kind = 'worker' AND w.retired_at IS NULL
         WHERE m.workspace_id = ? AND m.id = ?",
    )
    .bind(workspace_id)
    .bind(message_id)
    .fetch_one(&mut *db)
    .await?;
    let coordinator: &str = row.try_get("coordinator")?;
    let coordinator_id: &str = row.try_get("coordinator_id")?;
    let department: &str = row.try_get("department")?;
    let worker: Option<&str> = row.try_get("worker")?;
    let text: Vec<char> = body.chars().collect();
    // A synthetic ellipsis can hide part of a longer word or domain.
    // Only a complete result has a known boundary at the end of the text.
    let complete = !truncated && text.len() <= MAX_SCALARS;
    let mut mentions = Vec::new();
    let mut cursor = 0;
    let mut quote_end = 0;
    while cursor < text.len() && cursor < MAX_SCALARS {
        let start = cursor;
        cursor += 1;
        // In a quoted email address, both the local part and the domain
        // can look like mentions. Skip through the address separator.
        // Keep scanning inside ordinary prose, but never treat its closing
        // quote as the opening quote of another possible address.
        if text[start] == '"' && start >= quote_end && (start == 0 || text[start - 1] != '\\') {
            quote_end = start;
            if quoted(&text, &mut quote_end).is_some() && text.get(quote_end) == Some(&'@') {
                cursor = quote_end + 1;
            }
            continue;
        }
        if text[start] != '@' || !at_start(&text[..start]) {
            continue;
        }
        let Some(key) = read_name(&text, &mut cursor) else {
            continue;
        };
        if cursor > MAX_SCALARS || !at_end(&text[cursor..], complete) {
            continue;
        }
        let (kind, actor_id) = if key == coordinator {
            (MentionKind::Coordinator, coordinator_id)
        } else if key == department {
            (MentionKind::Department, coordinator_id)
        } else if Some(key.as_str()) == worker {
            (MentionKind::Worker, row.try_get::<&str, _>("worker_id")?)
        } else {
            continue;
        };
        if mentions.len() == MAX_MENTIONS {
            if message_kind == MessageKind::Result {
                break;
            }
            return Err(ErrorCode::InvalidInput);
        }
        mentions.push((start as i64, cursor as i64, actor_id, kind));
    }

    if mentions.is_empty() {
        return Ok(false);
    }
    let mut insert = QueryBuilder::new(
        "INSERT INTO message_mention (workspace_id, message_id, start, end, actor_id, kind) ",
    );
    insert.push_values(mentions, |mut values, (start, end, actor, kind)| {
        values
            .push_bind(workspace_id)
            .push_bind(message_id)
            .push_bind(start)
            .push_bind(end)
            .push_bind(actor)
            .push_bind(kind);
    });
    insert.build().execute(&mut *db).await?;
    Ok(true)
}

fn separator(c: char) -> bool {
    ",;，、；،؛".contains(c)
}

fn at_start(prefix: &[char]) -> bool {
    let Some(&last) = prefix.last() else {
        return true;
    };
    if matches!(last, '"' | '\'') {
        return prefix.len() == 1 || prefix[prefix.len() - 2].is_whitespace();
    }
    last.is_whitespace() || separator(last) || "([{<“‘「『【（《".contains(last)
}

fn closing(c: char) -> bool {
    matches!(c, '"' | '\'' | '>' | '…')
        || CodePointSetData::new::<TerminalPunctuation>().contains(c)
        || matches!(
            CodePointMapData::<GeneralCategory>::new().get(c),
            GeneralCategory::ClosePunctuation | GeneralCategory::FinalPunctuation
        )
}

fn at_end(rest: &[char], complete: bool) -> bool {
    let end = rest.iter().take_while(|c| closing(**c)).count();
    match rest.get(end) {
        // A result cut off just after a dot might continue as a domain.
        None => complete,
        Some('@') => end == 1 && separator(rest[0]),
        Some(c) => c.is_whitespace(),
    }
}

// Return the contents without the enclosing quotes. Leave escapes intact
// so mention syntax can be stricter than a quoted email local part.
fn quoted<'a>(text: &'a [char], cursor: &mut usize) -> Option<&'a [char]> {
    *cursor += 1;
    let from = *cursor;
    while let Some(&c) = text.get(*cursor) {
        *cursor += 1;
        match c {
            '"' => return Some(&text[from..*cursor - 1]),
            '\\' => *cursor += 1,
            '\r' | '\n' => break,
            _ => {}
        }
    }
    None
}

// Consume the entire token before comparing it, including invalid quoted
// tokens. A prefix of an email address or a longer word is never a mention.
fn read_name(text: &[char], cursor: &mut usize) -> Option<String> {
    if text.get(*cursor) == Some(&'"') {
        let mut chars = quoted(text, cursor)?.iter().copied();
        let mut name = String::new();
        while let Some(c) = chars.next() {
            if c == '\\' {
                let escaped = chars.next()?;
                if !matches!(escaped, '\\' | '"') {
                    return None;
                }
                name.push(escaped);
            } else {
                name.push(c);
            }
        }
        return Some(name_key(&name));
    }
    let from = *cursor;
    while text
        .get(*cursor)
        .is_some_and(|c| !c.is_whitespace() && !closing(*c))
    {
        *cursor += 1;
    }
    let name = name_key(&text[from..*cursor].iter().collect::<String>());
    // Marks include Thai vowels and the combining dot from case-folding İ.
    let categories = CodePointMapData::<GeneralCategory>::new();
    // Keep internal join controls in the key. Removing one can change the
    // spelling, and a visually close name must not trigger a different actor.
    let word = name.char_indices().all(|(i, c)| {
        c.is_alphanumeric()
            || GeneralCategoryGroup::Mark.contains(categories.get(c))
            || (matches!(c, '\u{200c}' | '\u{200d}') && i > 0 && i + c.len_utf8() < name.len())
    });
    (word && !name.is_empty()).then_some(name)
}
