use std::time::Duration;

use akaito_protocol::{MAX_TEXT_CHARS, Outcome, RuntimeEvent};
use serde_json::{Value, json};
use tokio::time::sleep;
use uuid::Uuid;

use super::{Context, Error, script::Step};
use crate::{now_ms, runtime::mcp};

pub(super) enum Next {
    Continue,
    Approval { id: String, expires_at: i64 },
    Finished(Outcome),
}

pub(super) fn finish(outcome: Outcome, reason: &str, result: &str) -> RuntimeEvent {
    RuntimeEvent::TurnFinished {
        outcome,
        native_stop_reason: Some(reason.into()),
        result: result.into(),
    }
}

fn started(id: &str, name: &str, summary: &str) -> RuntimeEvent {
    RuntimeEvent::ToolStarted {
        native_id: id.into(),
        name: name.into(),
        summary: summary.into(),
    }
}

fn finished(id: String, summary: &str) -> RuntimeEvent {
    RuntimeEvent::ToolFinished {
        native_id: id,
        summary: summary.into(),
    }
}

pub(super) async fn decision(context: &Context, id: String, allowed: bool) -> Result<(), Error> {
    let summary = if allowed {
        "Allowed once. 한 번 허용했습니다."
    } else {
        "Permission denied. 요청이 거부되었습니다."
    };
    context.emit(finished(id, summary)).await?;
    if !allowed {
        context
            .emit(finish(Outcome::Failed, "denied", summary))
            .await?;
    }
    Ok(())
}

pub(super) async fn run(
    context: &Context,
    step: &Step,
    task: &str,
    issue: &mut Option<Uuid>,
) -> Result<Next, Error> {
    match step {
        Step::Text { .. } | Step::Echo {} => {
            let mut rest = match step {
                Step::Text { text } => text.as_str(),
                _ => task,
            };
            while !rest.is_empty() {
                let split = rest
                    .char_indices()
                    .nth(MAX_TEXT_CHARS)
                    .map_or(rest.len(), |(i, _)| i);
                let (chunk, remaining) = rest.split_at(split);
                context
                    .emit(RuntimeEvent::TextDelta { text: chunk.into() })
                    .await?;
                rest = remaining;
            }
        }
        Step::Delay { ms } => sleep(Duration::from_millis(*ms)).await,
        Step::Progress {
            summary,
            update,
            result,
        } => {
            let id = Uuid::new_v4().to_string();
            context.emit(started(&id, "simulation", summary)).await?;
            context
                .emit(RuntimeEvent::ToolUpdated {
                    native_id: id.clone(),
                    summary: update.clone(),
                })
                .await?;
            context.emit(finished(id, result)).await?;
        }
        Step::Usage {
            input_tokens,
            output_tokens,
        } => {
            context
                .emit(RuntimeEvent::Usage {
                    input_tokens: *input_tokens,
                    output_tokens: *output_tokens,
                })
                .await?;
        }
        Step::Approval {
            summary,
            timeout_ms,
        } => {
            let id = Uuid::new_v4().to_string();
            context.emit(started(&id, "simulation", summary)).await?;
            let expires_at = now_ms() + timeout_ms;
            context
                .emit(RuntimeEvent::RequestPending {
                    native_id: id.clone(),
                    approval_id: Uuid::new_v4(),
                    kind: "simulation".into(),
                    summary: summary.clone(),
                    expires_at,
                })
                .await?;
            return Ok(Next::Approval { id, expires_at });
        }
        Step::Finish { outcome, result } => {
            let reason = if *outcome == Outcome::Succeeded {
                "completed"
            } else {
                "failed"
            };
            context.emit(finish(*outcome, reason, result)).await?;
            return Ok(Next::Finished(*outcome));
        }
        tool => return invoke(context, tool, issue).await,
    }
    Ok(Next::Continue)
}

// Read only the relevant receipt fields. Never put reply text, relay
// settings or an unverified issue ID in a later message or tool call.
fn receipt(reply: &Value, name: &str, department: Uuid, expected: Option<Uuid>) -> Option<Uuid> {
    let id = |path: &str| reply.pointer(path)?.as_str()?.parse::<Uuid>().ok();
    if name == "read_issue" {
        return (id("/issue/department_id")? == department && Some(id("/issue/id")?) == expected)
            .then_some(expected?);
    }
    if id("/department_id")? != department {
        return None;
    }
    let target = id("/issue_id")?;
    if name != "create_issue" && Some(target) != expected {
        return None;
    }
    if name == "start_issue" {
        id("/run_id")?;
    }
    if name == "comment" {
        id("/message_id")?;
    }
    Some(target)
}

async fn invoke(context: &Context, step: &Step, issue: &mut Option<Uuid>) -> Result<Next, Error> {
    let (name, args, summary) = match step {
        Step::CreateIssue { title, body } => (
            "create_issue",
            json!({"title":title,"body":body}),
            "Opening an issue · 이슈 만드는 중",
        ),
        Step::StartIssue {} => (
            "start_issue",
            json!({"issue_id":issue}),
            "Starting work · 작업 시작 중",
        ),
        Step::ReadIssue {} => (
            "read_issue",
            json!({"issue_id":issue}),
            "Reading the issue · 이슈 읽는 중",
        ),
        Step::Comment { body } => (
            "comment",
            json!({"issue_id":issue,"body":body}),
            "Posting a comment · 댓글 남기는 중",
        ),
        Step::RequestReview {} => (
            "request_review",
            json!({"issue_id":issue}),
            "Requesting review · 검토 요청 중",
        ),
        _ => return Err(Error::InvalidContext),
    };
    let id = Uuid::new_v4().to_string();
    context.emit(started(&id, name, summary)).await?;
    // ToolStarted can fill the final slot. Wait before dispatching any
    // effect. Only this producer emits events, so releasing the permit
    // leaves space for the reply and keeps validation in Context::emit.
    drop(context.events.reserve().await.map_err(|_| super::LOST)?);
    let target = mcp::call(context.mcp(), name, args)
        .await
        .ok()
        .and_then(|reply| receipt(&reply, name, context.start().department_id, *issue));
    let Some(target) = target else {
        let summary = "Could not confirm the tool result. 도구 실행 결과를 확인할 수 없습니다.";
        context.emit(finished(id, summary)).await?;
        context
            .emit(finish(Outcome::Failed, "tool_error", summary))
            .await?;
        return Ok(Next::Finished(Outcome::Failed));
    };
    *issue = (name != "start_issue").then_some(target);
    context
        .emit(finished(id, "Completed. 완료했습니다."))
        .await?;
    Ok(Next::Continue)
}
