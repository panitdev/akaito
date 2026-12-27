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

use super::{Context, Error, LOST, MAX_IDS, Session, Turn, mcp, text};
use crate::now_ms;

const LIFETIME_MS: i64 = 30 * 60 * 1000;
const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE: &str = "item/fileChange/requestApproval";
const MCP: &str = "mcpServer/elicitation/request";

pub(super) struct Request {
    approval_id: Uuid,
    id: Value,
    pub item: String,
    pub changed: bool,
    mcp: bool,
    expires_at: i64,
}

pub(super) struct McpCall {
    tool: &'static str,
    arguments: Value,
    ambiguous: bool,
}

fn reviewable_argument(value: &str) -> bool {
    if value.is_empty() {
        return true; // create_issue allows an empty body.
    }
    // Check words before JSON escaping, including credential assignments
    // inside quoted text. Compact JSON shows line breaks as literal escapes.
    if value.len() > MAX_TEXT_CHARS {
        return false;
    }
    let words = value.replace(['\n', '\r', '\t'], " ");
    let lower = words.to_ascii_lowercase().replace(['"', '\''], "");
    if !text::reviewable(&words) || !text::reviewable(&lower) {
        return false;
    }
    ![
        "api-key:",
        "api_key:",
        "bearer:",
        "access_token",
        "refresh_token",
        "client_secret",
        "private key",
        "www.",
        "mailto:",
        "javascript:",
        "data:text/",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

impl Turn {
    // Only live tool items occupy space here (at most PAGE_SIZE). Never
    // retain raw output, service metadata or unreviewable arguments.
    pub(super) fn track_call(
        &mut self,
        context: &Context,
        id: &str,
        tool: &'static str,
        arguments: &Value,
    ) {
        if self.calls.len() >= PAGE_SIZE {
            return; // The same bound on active tool items rejects this start.
        }
        let start = context.start();
        let issue = start.issue.as_ref().map(|issue| issue.id);
        let Ok(fields) = mcp::validate_arguments(start.role, issue, tool, arguments) else {
            return;
        };
        if fields
            .values()
            .filter_map(Value::as_str)
            .any(|s| !reviewable_argument(s))
        {
            return;
        }
        // The elicitation has no item ID. Overlapping identical calls
        // invalidate even an earlier, still pending human review.
        let mut ambiguous = false;
        for call in self.calls.values_mut() {
            if call.tool == tool && call.arguments == *arguments {
                call.ambiguous = true;
                ambiguous = true;
            }
        }
        self.calls.insert(
            id.into(),
            McpCall {
                tool,
                arguments: arguments.clone(),
                ambiguous,
            },
        );
    }

    fn confirmation(&self, params: &Value) -> Option<(String, String)> {
        let meta = &params["_meta"];
        // Codex 0.180.0 supplies an opaque approval marker. It is not
        // authority. Accept only a fieldless form for our private relay.
        if params["serverName"] != "akaito"
            || !params["environmentId"].is_null()
            || params["mode"] != "form"
            || !params["message"].is_string()
            || params["requestedSchema"] != json!({"type":"object","properties":{}})
            || params.as_object()?.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "threadId"
                        | "turnId"
                        | "environmentId"
                        | "serverName"
                        | "mode"
                        | "message"
                        | "requestedSchema"
                        | "_meta"
                        | "startedAtMs"
                )
            })
            || meta["codex_approval_kind"].as_str()?.trim().is_empty()
            || meta.as_object()?.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "codex_approval_kind"
                        | "tool_name"
                        | "tool_params"
                        | "tool_params_display"
                        | "tool_description"
                        | "persist"
                )
            })
            || meta.get("persist").is_some_and(|v| !v.is_array())
        {
            return None;
        }
        let name = meta["tool_name"].as_str()?;
        let name = name.strip_prefix("mcp__akaito__").unwrap_or(name);
        let (item, call) = self.calls.iter().find(|(_, call)| {
            !call.ambiguous && call.tool == name && call.arguments == meta["tool_params"]
        })?;
        let summary = format!(
            "Allow Akaito tool once · Akaito 도구 한 번 허용\n{}\n{}",
            call.tool, call.arguments
        );
        Some((item.clone(), summary))
    }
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
            MCP => json!({"action":"decline"}),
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
        if !matches!(method, COMMAND | FILE | MCP) {
            return self.decline(method, id).await;
        }
        let turn = match self.active(params) {
            Err(_) if method == MCP => return self.decline(method, id).await,
            result => result?,
        };
        let now = now_ms();
        // Elicitations have no native timestamp. Start their deadline at
        // receipt, honoring any earlier timestamp if supplied.
        let started = match params.get("startedAtMs") {
            None if method == MCP => now,
            value => value.and_then(Value::as_i64).unwrap_or_default(),
        };
        let expires_at = started.min(now).saturating_add(LIFETIME_MS);
        if turn.stopping || now >= expires_at || self.requests.len() >= PAGE_SIZE {
            return self.decline(method, id).await;
        }
        let (kind, item, summary) = if method == MCP {
            let Some((item, summary)) = turn.confirmation(params) else {
                return self.decline(method, id).await;
            };
            if !self.mcp_offered.insert(item.clone()) {
                return self.decline(method, id).await;
            }
            ("mcp", item, summary)
        } else {
            let item = text::id(&params["itemId"])?;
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
            (kind, item.into(), summary)
        };
        if summary.chars().count() > MAX_TEXT_CHARS {
            return self.decline(method, id).await;
        }
        let approval_id = Uuid::new_v4();
        self.requests.insert(
            native_id.clone(),
            Request {
                approval_id,
                id: id.clone(),
                item,
                changed: false,
                mcp: method == MCP,
                expires_at,
            },
        );
        self.context
            .emit(RuntimeEvent::RequestPending {
                approval_id,
                native_id,
                kind: kind.into(),
                summary,
                expires_at,
            })
            .await
    }

    pub(super) async fn resolved(&mut self, params: &Value) -> Result<String, Error> {
        let id = request_id(&params["requestId"])?;
        if !self.seen.contains(&id) {
            return Err(LOST);
        }
        // Also withdraw unsolicited native cancellations. A late human
        // response will then return TooLate and cannot create a receipt.
        if let Some(request) = self.requests.remove(&id) {
            self.context
                .emit(RuntimeEvent::RequestWithdrawn {
                    approval_id: request.approval_id,
                })
                .await?;
        }
        Ok(id)
    }

    pub(super) async fn respond(&mut self, native_id: &str, allow: bool) -> Result<bool, Error> {
        let turn = self.turn.as_ref().ok_or(Error::TooLate)?;
        let request = self.requests.get(native_id).ok_or(Error::TooLate)?;
        let remaining = request.expires_at - now_ms();
        let allowed = allow
            && !turn.stopping
            && !request.changed
            && remaining > 0
            && (!request.mcp
                || turn
                    .calls
                    .get(&request.item)
                    .is_some_and(|call| !call.ambiguous));
        let allowed = if allowed {
            let result = if request.mcp {
                json!({"action":"accept","content":{}})
            } else {
                json!({"decision":"accept"})
            };
            let grant = self.pipe.grant(
                json!({"id":request.id,"result":result}),
                &self.context,
                request.expires_at,
            );
            timeout(Duration::from_millis(remaining as u64), grant)
                .await
                .unwrap_or(Ok(false))?
        } else {
            false
        };
        if !allowed {
            let result = if request.mcp {
                json!({"action":"decline"})
            } else {
                json!({"decision":"decline"})
            };
            self.pipe
                .write(json!({"id":request.id,"result":result}))
                .await?;
        }
        // Only this request now awaits confirmation. Resolutions for other
        // requests during the wait are still unsolicited withdrawals.
        self.requests.remove(native_id);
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
