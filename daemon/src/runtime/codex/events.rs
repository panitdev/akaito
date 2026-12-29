//! Project public v2 notifications onto the Akaito stream. Nothing from
//! stderr, raw output, reasoning or diagnostics. Only a correlated human
//! confirmation can expose reviewed tool arguments.
use std::collections::HashMap;

use akaito_protocol::{MAX_TEXT_CHARS, Outcome, PAGE_SIZE, RuntimeEvent, terminal_text};
use serde_json::Value;

use super::{Context, Error, LOST, Session, approvals, mcp, text};

pub(super) struct Turn {
    pub id: String,
    pub stopping: bool,
    pub files: HashMap<String, String>,
    pub calls: HashMap<String, approvals::McpCall>,
    started: bool,
    // Whether this item has already reported an output update.
    tools: HashMap<String, bool>,
    message: Option<Message>,
    answer: String,
}

#[derive(Default)]
struct Message {
    id: String,
    filter: text::Filter,
    // Native completion text is authoritative. Retain a bounded fallback
    // for providers which send only deltas before the terminal notification.
    fallback: String,
    chars: usize,
}

impl Message {
    async fn delta(&mut self, context: &Context, delta: &str, end: bool) -> Result<(), Error> {
        let public = self.filter.push(delta, end)?;
        for c in public.chars().take(MAX_TEXT_CHARS + 1 - self.chars) {
            self.fallback.push(c);
            self.chars += 1;
        }
        text::stream(context, &public).await
    }
}

impl Session {
    pub(super) fn active(&self, params: &Value) -> Result<&Turn, Error> {
        self.turn
            .as_ref()
            .filter(|t| {
                params["threadId"].as_str() == self.thread.as_deref() && params["turnId"] == t.id
            })
            .ok_or(LOST)
    }

    pub(super) async fn receive(&mut self, frame: &Value) -> Result<Option<String>, Error> {
        let method = frame["method"].as_str().ok_or(LOST)?;
        let params = &frame["params"];
        if let Some(id) = frame.get("id") {
            self.request(method, id, params).await?;
            return Ok(None);
        }
        if !params["threadId"].is_null()
            && let Some(id) = &self.thread
            && params["threadId"] != *id
        {
            return Err(LOST);
        }
        match method {
            "thread/started" => self.bind(&params["thread"])?,
            "thread/settings/updated" => {
                if params["threadId"].as_str().is_none() {
                    return Err(LOST);
                }
                self.check_policy(&params["threadSettings"], "sandboxPolicy")?;
            }
            "thread/closed"
            | "thread/deleted"
            | "thread/reverted"
            | "hook/started"
            | "item/autoApprovalReview/started" => return Err(LOST),
            "mcpServer/startupStatus/updated" if !params["threadId"].is_null() => {
                if params["name"] != "akaito"
                    || !matches!(params["status"].as_str(), Some("starting" | "ready"))
                {
                    return Err(LOST);
                }
            }
            "serverRequest/resolved" => {
                if self.thread.is_none() || params["threadId"].as_str() != self.thread.as_deref() {
                    return Err(LOST);
                }
                return self.resolved(params).await.map(Some);
            }
            "turn/started" | "turn/completed" => {
                let turn = self.turn.as_mut().ok_or(LOST)?;
                let native = &params["turn"];
                if params["threadId"].as_str() != self.thread.as_deref() || native["id"] != turn.id
                {
                    return Err(LOST);
                }
                if method == "turn/started" {
                    if turn.started || native["status"] != "inProgress" {
                        return Err(LOST);
                    }
                    turn.started = true;
                } else {
                    let turn = self.turn.take().ok_or(LOST)?;
                    let event = turn.finish(&self.context, native).await?;
                    if matches!(
                        event,
                        RuntimeEvent::TurnFinished {
                            outcome: Outcome::Succeeded,
                            ..
                        }
                    ) {
                        self.ready = Some(true);
                    }
                    self.requests.clear();
                    self.context.emit(event).await?;
                }
            }
            // A resume can replay the previous turn's totals while we
            // verify MCP. They are not usage from the new attempt.
            "thread/tokenUsage/updated"
                if self.ready == Some(true)
                    && self.turns.is_empty()
                    && self.thread.is_some()
                    && params["threadId"].as_str() == self.thread.as_deref() => {}
            "thread/tokenUsage/updated"
            | "item/started"
            | "item/completed"
            | "item/agentMessage/delta"
            | "item/mcpToolCall/progress"
            | "item/commandExecution/outputDelta"
            | "item/fileChange/patchUpdated"
            | "item/fileChange/outputDelta" => {
                self.active(params)?;
                // Never transfer an approval to a superseding patch, even
                // if the runtime reuses the same ID and target filenames.
                match method {
                    "item/fileChange/patchUpdated" | "item/completed" => {
                        let id = if method == "item/completed" {
                            &params["item"]["id"]
                        } else {
                            &params["itemId"]
                        };
                        for request in self.requests.values_mut().filter(|r| *id == r.item) {
                            request.changed = true;
                        }
                    }
                    _ => {}
                }
                self.turn
                    .as_mut()
                    .ok_or(LOST)?
                    .event(&self.context, method, params)
                    .await?;
            }
            // Ignore diagnostics and unsupported notifications, never reply
            // to one or use one as proof of success or cancellation.
            _ => {}
        }
        Ok(None)
    }
}

impl Turn {
    pub fn start(turn: &Value) -> Result<Self, Error> {
        if turn["status"] != "inProgress" || !turn["error"].is_null() || !turn["items"].is_array() {
            return Err(LOST);
        }
        Ok(Self {
            id: text::id(&turn["id"])?.into(),
            stopping: false,
            started: false,
            message: None,
            answer: String::new(),
            tools: HashMap::new(),
            files: HashMap::new(),
            calls: HashMap::new(),
        })
    }

    fn patch(&mut self, context: &Context, id: &str, changes: &Value) -> Result<(), Error> {
        if let Some(list) = approvals::files(context.cwd(), changes) {
            self.files.insert(id.to_owned(), list);
            if self.files.len() > PAGE_SIZE {
                return Err(LOST);
            }
        } else {
            self.files.remove(id);
        }
        Ok(())
    }

    async fn event(
        &mut self,
        context: &Context,
        method: &str,
        params: &Value,
    ) -> Result<(), Error> {
        match method {
            "thread/tokenUsage/updated" => {
                let tokens = &params["tokenUsage"]["total"];
                context
                    .emit(RuntimeEvent::Usage {
                        input_tokens: tokens["inputTokens"].as_i64().ok_or(LOST)?,
                        output_tokens: tokens["outputTokens"].as_i64().ok_or(LOST)?,
                    })
                    .await
            }
            "item/started" | "item/completed" => {
                self.item(context, &params["item"], method == "item/started")
                    .await
            }
            "item/agentMessage/delta" => {
                let id = text::id(&params["itemId"])?;
                let message = self.message.get_or_insert_with(|| Message {
                    id: id.into(),
                    ..Message::default()
                });
                if message.id != id {
                    return Err(LOST);
                }
                message
                    .delta(context, params["delta"].as_str().ok_or(LOST)?, false)
                    .await
            }
            _ => {
                let id = text::id(&params["itemId"])?;
                let summary = if method == "item/fileChange/patchUpdated" {
                    self.patch(context, id, &params["changes"])?;
                    "Preparing edits · 변경 사항 준비 중"
                } else {
                    "Received tool output · 도구 출력 수신"
                };
                // One safe update per item, irrespective of output volume.
                if let Some(sent) = self.tools.get_mut(id)
                    && !*sent
                {
                    *sent = true;
                    context
                        .emit(RuntimeEvent::ToolUpdated {
                            native_id: id.into(),
                            summary: summary.into(),
                        })
                        .await?;
                }
                Ok(())
            }
        }
    }

    async fn item(&mut self, context: &Context, item: &Value, start: bool) -> Result<(), Error> {
        let kind = item["type"].as_str().ok_or(LOST)?;
        let id = text::id(&item["id"])?;
        if start && self.calls.contains_key(id) {
            return Err(LOST);
        }
        if !start {
            self.calls.remove(id);
        }
        let (name, summary) = match kind {
            "agentMessage" => {
                if !start {
                    let public = text::public(item["text"].as_str().ok_or(LOST)?)?;
                    if let Some(mut message) = self.message.take() {
                        if message.id != id {
                            return Err(LOST);
                        }
                        message.delta(context, "", true).await?;
                    } else {
                        text::stream(context, &public).await?;
                    }
                    if item["phase"] != "commentary" {
                        self.answer = terminal_text(&public);
                    }
                }
                return Ok(());
            }
            "fileChange" => {
                if start {
                    self.patch(context, id, &item["changes"])?;
                } else {
                    self.files.remove(id);
                }
                ("apply_patch", "Editing files · 파일 수정 중")
            }
            "commandExecution" => {
                let summary = match item["commandActions"].as_array().map(Vec::as_slice) {
                    Some([action]) if action["type"] == "read" => "Reading a file · 파일 읽는 중",
                    Some([action]) if action["type"] == "listFiles" => {
                        "Listing files · 파일 목록 확인 중"
                    }
                    Some([action]) if action["type"] == "search" => {
                        "Searching files · 파일 검색 중"
                    }
                    _ => "Running a command · 명령 실행 중",
                };
                ("shell", summary)
            }
            "mcpToolCall" => {
                let tool = mcp::tool_names(context.start().role)
                    .find(|name| item["tool"] == *name && item["server"] == "akaito")
                    .ok_or(LOST)?;
                if start {
                    if item["status"] != "inProgress"
                        || !item["environmentId"].is_null()
                        || !item["appContext"].is_null()
                        || !item["pluginId"].is_null()
                        || !item["mcpAppResourceUri"].is_null()
                        || !item["mcpAppUi"].is_null()
                        || !item["error"].is_null()
                        || !item["result"].is_null()
                    {
                        return Err(LOST);
                    }
                    self.track_call(context, id, tool, &item["arguments"]);
                }
                let summary = match tool {
                    "list_issues" => "Listing issues · 이슈 목록 확인 중",
                    "read_issue" => "Reading the issue · 이슈 읽는 중",
                    "create_issue" => "Opening an issue · 이슈 만드는 중",
                    "start_issue" => "Starting work · 작업 시작 중",
                    "message_worker" => "Messaging the worker · 담당자에게 메시지 보내는 중",
                    "comment" => "Posting a comment · 댓글 남기는 중",
                    "set_status" => "Changing status · 상태 변경 중",
                    "stop_run" => "Requesting a stop · 중지 요청 중",
                    "ask_coordinator" => "Asking the coordinator · 코디네이터에게 질문하는 중",
                    "request_review" => "Requesting review · 검토 요청 중",
                    _ => return Err(LOST),
                };
                (tool, summary)
            }
            "collabAgentToolCall" | "subAgentActivity" | "webSearch" | "hookPrompt" => {
                return Err(LOST);
            }
            _ => return Ok(()),
        };
        if start {
            if self.tools.len() >= PAGE_SIZE || self.tools.insert(id.into(), false).is_some() {
                return Err(LOST);
            }
            context
                .emit(RuntimeEvent::ToolStarted {
                    native_id: id.into(),
                    name: name.into(),
                    summary: summary.into(),
                })
                .await
        } else {
            self.tools.remove(id);
            let summary = match item["status"].as_str() {
                Some("completed") => "Completed · 완료",
                Some("failed") => "Tool failed · 도구 실행 실패",
                Some("declined") => "Denied · 거부됨",
                _ => return Err(LOST),
            };
            context
                .emit(RuntimeEvent::ToolFinished {
                    native_id: id.into(),
                    summary: summary.into(),
                })
                .await
        }
    }

    async fn finish(mut self, context: &Context, turn: &Value) -> Result<RuntimeEvent, Error> {
        let items = turn["items"].as_array().ok_or(LOST)?;
        let reason = turn["status"].as_str().ok_or(LOST)?;
        let (outcome, fallback) = match reason {
            "completed" if turn["error"].is_null() => {
                (Outcome::Succeeded, "Completed. 완료했습니다.")
            }
            "failed" => (Outcome::Failed, "Codex failed. Codex 실행에 실패했습니다."),
            "interrupted" if self.stopping => (Outcome::Canceled, "Stopped. 중지했습니다."),
            "interrupted" => (Outcome::Interrupted, "Interrupted. 실행이 중단되었습니다."),
            _ => return Err(LOST),
        };
        if let Some(mut message) = self.message {
            message.delta(context, "", true).await?;
            self.answer = message.fallback;
        }
        if let Some(last) = items
            .iter()
            .rev()
            .find(|item| item["type"] == "agentMessage" && item["phase"] != "commentary")
        {
            self.answer = text::public(last["text"].as_str().ok_or(LOST)?)?;
        }
        Ok(RuntimeEvent::TurnFinished {
            outcome,
            native_stop_reason: Some(reason.into()),
            result: if self.answer.trim().is_empty() {
                fallback.into()
            } else {
                self.answer
            },
        })
    }
}
