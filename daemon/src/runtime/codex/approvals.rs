//! Native requests are scoped to this process, thread and active turn.
//! A decision is a response to one JSON-RPC request, never a rule.
use std::{
    path::{Component, Path},
    time::Duration,
};

use akaito_protocol::{MAX_TEXT_CHARS, PAGE_SIZE, RuntimeEvent};
use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

use super::{Error, LOST, MAX_IDS, Session, text};
use crate::now_ms;

const LIFETIME_MS: i64 = 30 * 60 * 1000;
const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE: &str = "item/fileChange/requestApproval";

pub(super) struct Request {
    id: Value,
    pub item: String,
    pub changed: bool,
    expires_at: i64,
}

fn request_id(id: &Value) -> Result<String, Error> {
    if let Some(n) = id.as_i64() {
        return Ok(format!("number:{n}"));
    }
    Ok(format!("string:{}", text::id(id)?))
}

fn relative<'a>(cwd: &Path, path: &'a str) -> Option<&'a str> {
    let path = Path::new(path);
    let path = if path.is_absolute() {
        path.strip_prefix(cwd).ok()?
    } else {
        path
    };
    let value = path.to_str()?;
    (path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && text::reviewable(value))
    .then_some(value)
}

pub(super) fn files(cwd: &Path, changes: &Value) -> Option<String> {
    let changes = changes.as_array()?;
    if changes.is_empty() || changes.len() > PAGE_SIZE {
        return None;
    }
    let mut detail = String::new();
    for change in changes {
        let path = relative(cwd, change["path"].as_str()?)?;
        let kind = &change["kind"];
        let action = match kind["type"].as_str()? {
            "add" => "Add · 추가",
            "delete" => "Delete · 삭제",
            "update" => "Edit · 수정",
            _ => return None,
        };
        detail.push_str(&format!("\n{action}  {path}"));
        if !kind["move_path"].is_null() {
            detail.push_str(" → ");
            detail.push_str(relative(cwd, kind["move_path"].as_str()?)?);
        }
        if detail.len() > MAX_TEXT_CHARS {
            return None;
        }
    }
    Some(detail)
}

fn command(cwd: &Path, params: &Value) -> Option<String> {
    if params.get("kind").is_some_and(|kind| kind != "command")
        || !params["networkApprovalContext"].is_null()
    {
        return None;
    }
    let dir = params["cwd"].as_str()?;
    let dir = if Path::new(dir) == cwd {
        "."
    } else {
        relative(cwd, dir)?
    };
    let raw = params["command"].as_str()?;
    // Recognize the standard wrapper without sending a machine path.
    let command = ["/bin/", "/usr/bin/"]
        .iter()
        .find_map(|prefix| {
            raw.strip_prefix(prefix).filter(|body| {
                matches!(
                    body.split_once(' '),
                    Some(("sh" | "bash" | "zsh" | "dash", _))
                )
            })
        })
        .unwrap_or(raw);
    text::reviewable(command)
        .then(|| format!("Run outside the sandbox · 샌드박스 밖에서 실행\n{dir} $ {command}"))
}

impl Session {
    async fn decline(&mut self, method: &str, id: &Value) -> Result<(), Error> {
        let result = match method {
            COMMAND | FILE => json!({"decision":"decline"}),
            "item/permissions/requestApproval" => json!({"permissions":{}, "scope":"turn"}),
            "mcpServer/elicitation/request" => json!({"action":"decline"}),
            "item/tool/requestUserInput" => json!({"answers":{}}),
            "applyPatchApproval" | "execCommandApproval" => json!({"decision":"abort"}),
            _ => {
                return self
                    .pipe
                    .write(json!({
                        "id":id,"error":{"code":-32601,"message":"Unsupported request"}
                    }))
                    .await;
            }
        };
        self.pipe.write(json!({"id":id,"result":result})).await
    }

    pub(super) async fn request(
        &mut self,
        method: &str,
        id: &Value,
        params: &Value,
    ) -> Result<(), Error> {
        let native_id = request_id(id)?;
        if self.seen.len() >= MAX_IDS || !self.seen.insert(native_id.clone()) {
            return Err(LOST);
        }
        if !matches!(method, COMMAND | FILE) {
            return self.decline(method, id).await;
        }
        let turn = self.active(params)?;
        let item = text::id(&params["itemId"])?;
        let now = now_ms();
        let expires_at = params["startedAtMs"]
            .as_i64()
            .unwrap_or_default()
            .min(now)
            .saturating_add(LIFETIME_MS);
        if turn.stopping || now >= expires_at || self.requests.len() >= PAGE_SIZE {
            return self.decline(method, id).await;
        }
        let (kind, summary) = if method == COMMAND {
            ("command", command(self.context.cwd(), params))
        } else {
            // A grantRoot requests persistent authority. Require the complete
            // one-shot file list from this very same native item instead.
            let files = turn
                .files
                .get(item)
                .filter(|_| params["grantRoot"].is_null());
            (
                "file",
                files.map(|paths| format!("Apply file changes · 파일 변경 적용{paths}")),
            )
        };
        let Some(mut summary) = summary else {
            return self.decline(method, id).await;
        };
        if let Some(reason) = params["reason"].as_str().filter(|s| text::reviewable(s)) {
            summary.push_str(&format!("\nReason · 이유  {reason}"));
        }
        if summary.chars().count() > MAX_TEXT_CHARS {
            return self.decline(method, id).await;
        }
        self.requests.insert(
            native_id.clone(),
            Request {
                id: id.clone(),
                item: item.into(),
                changed: false,
                expires_at,
            },
        );
        self.context
            .emit(RuntimeEvent::RequestPending {
                approval_id: Uuid::new_v4(),
                native_id,
                kind: kind.into(),
                summary,
                expires_at,
            })
            .await
    }

    pub(super) fn resolved(&mut self, params: &Value) -> Result<String, Error> {
        let id = request_id(&params["requestId"])?;
        if !self.seen.contains(&id) {
            return Err(LOST);
        }
        // Also withdraw unsolicited native cancellations. A late human
        // response will then return TooLate and cannot create a receipt.
        self.requests.remove(&id);
        Ok(id)
    }

    pub(super) async fn respond(&mut self, native_id: &str, allow: bool) -> Result<bool, Error> {
        let turn = self.turn.as_ref().ok_or(Error::TooLate)?;
        let request = self.requests.get(native_id).ok_or(Error::TooLate)?;
        let remaining = request.expires_at - now_ms();
        let allowed = allow && !turn.stopping && !request.changed && remaining > 0;
        let decision = if allowed { "accept" } else { "decline" };
        let write = self
            .pipe
            .write(json!({"id":request.id,"result":{"decision":decision}}));
        if allowed {
            // A blocked pipe must not extend the grant window. On timeout a
            // partial write is ambiguous, so never retry or issue a receipt.
            timeout(Duration::from_millis(remaining as u64), write)
                .await
                .map_err(|_| LOST)??;
        } else {
            write.await?;
        }
        loop {
            let (frame, _) = self.pipe.read().await?;
            if self.receive(&frame).await?.as_deref() == Some(native_id) {
                return Ok(allowed);
            }
            if self.turn.is_none() {
                return Err(Error::TooLate);
            }
        }
    }
}
