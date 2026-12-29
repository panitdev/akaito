use pyratite::IdentityId;
use serde::Serialize;
use sqlx::SqlitePool;
use uuid::Uuid;

use super::{
    ErrorCode, HumanAction, Receipt, Tool,
    issues::MessageStream,
    scope::{Authorized, RunCredential, Scope},
    views::{IssueDetail, IssueQuery, IssueView, Page, ThreadQuery},
};

/// Identity comes from the verified browser session.
pub async fn human(
    pool: &SqlitePool,
    identity: IdentityId,
    workspace_id: Uuid,
    request_id: Uuid,
    action: HumanAction,
) -> Result<Receipt, ErrorCode> {
    let mut scope = match Scope::human(pool, identity, workspace_id, request_id, &action).await? {
        Authorized::Execute(scope) => scope,
        Authorized::Replay(receipt) => return Ok(receipt),
    };
    let receipt = match action {
        HumanAction::CreateDepartment { settings } => scope.create_department(settings).await?,
        HumanAction::SaveDepartment {
            department_id,
            settings,
            ..
        }
        | HumanAction::UpdateDepartment {
            department_id,
            settings,
        } => scope.update_department(department_id, settings).await?,
        HumanAction::CancelWakeup {
            department_id,
            request_id,
        } => {
            let department_id = department_id.to_string();
            scope
                .end_wakeup(&department_id, "canceled", Some(request_id))
                .await?;
            Receipt {
                department_id,
                issue_id: None,
                message_id: None,
                run_id: None,
                delivery: None,
            }
        }
        HumanAction::Chat {
            department_id,
            body,
        } => scope.chat(department_id, &body).await?,
        HumanAction::CreateIssue {
            department_id,
            title,
            body,
            ..
        } => {
            scope
                .create_issue(Some(department_id), &title, &body)
                .await?
        }
        HumanAction::AddRelation {
            issue_id,
            related_id,
        } => scope.change_relation(issue_id, related_id, true).await?,
        HumanAction::RemoveRelation {
            issue_id,
            related_id,
        } => scope.change_relation(issue_id, related_id, false).await?,
        HumanAction::SetPriority { issue_id, priority } => {
            scope.set_priority(issue_id, priority).await?
        }
        HumanAction::AddLabel { issue_id, label } => {
            scope.change_label(issue_id, &label, true).await?
        }
        HumanAction::RemoveLabel { issue_id, label } => {
            scope.change_label(issue_id, &label, false).await?
        }
        HumanAction::UpdateIssue {
            issue_id,
            title,
            body,
        } => {
            scope
                .update_issue(issue_id, title.as_deref(), body.as_deref())
                .await?
        }
        HumanAction::ThreadComment {
            issue_id,
            body,
            stream,
        } => scope.comment(issue_id, &body, stream, true).await?,
        HumanAction::Comment {
            issue_id,
            body,
            stream,
        } => scope.comment(issue_id, &body, stream, false).await?,
        HumanAction::StartIssue { issue_id, fresh } => scope.start_issue(issue_id, fresh).await?,
        HumanAction::StartFresh { issue_id, .. } => scope.start_issue(issue_id, true).await?,
        HumanAction::MarkDone { issue_id, .. } => {
            scope
                .set_status(issue_id, super::issues::IssueStatus::Done)
                .await?
        }
        HumanAction::SetStatus { issue_id, status } => scope.set_status(issue_id, status).await?,
        HumanAction::StopRun { target_run_id } => scope.stop_run(target_run_id).await?,
    };
    scope.commit(receipt).await
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ToolReply {
    Issues(Page<IssueView>),
    Issue(Box<IssueDetail>),
    Receipt(Receipt),
    Presence {
        status: &'static str,
    },
    Offline {
        code: &'static str,
        last_seen_at: Option<i64>,
    },
}

/// The trusted transport supplies the credential and request ID. Decode
/// directly from the original JSON so duplicate fields remain visible.
pub async fn agent(
    pool: &SqlitePool,
    credential: &RunCredential,
    request_id: Uuid,
    payload: &[u8],
) -> Result<ToolReply, ErrorCode> {
    let tool: Tool = serde_json::from_slice(payload).map_err(|_| ErrorCode::InvalidInput)?;
    let notify = matches!(tool, Tool::NotifyWhenOnline { .. });
    let reply = |receipt: Receipt| {
        if notify {
            ToolReply::Presence {
                status: if receipt.run_id.is_some() {
                    "pending"
                } else {
                    "online"
                },
            }
        } else {
            ToolReply::Receipt(receipt)
        }
    };
    let deadline = super::scope::now_ms() + 10_000;
    let (mut scope, limited) = loop {
        let mut scope = match Scope::agent(pool, credential, request_id, &tool).await? {
            Authorized::Execute(scope) => scope,
            Authorized::Replay(receipt) => return Ok(reply(receipt)),
        };
        let limited = matches!(
            tool,
            Tool::MessageWorker { .. } | Tool::AskCoordinator { .. }
        ) && scope.call_limit_reached().await?;
        // Follow-ups use the existing run's queue even during a disconnect.
        let start = match tool {
            Tool::StartIssue { issue_id } => Some(issue_id),
            Tool::MessageWorker { issue_id, .. } if credential.is_builtin() && !limited => {
                let department = scope.department_id.clone().ok_or(ErrorCode::Forbidden)?;
                let active = scope
                    .active_run(&department, Some(&issue_id.to_string()))
                    .await?;
                active.is_none().then_some(issue_id)
            }
            _ => None,
        };
        if credential.is_builtin()
            && let Some(issue_id) = start
        {
            let machine = scope.target_machine(Some(issue_id)).await?;
            if !machine.online {
                let until = deadline.min(
                    credential
                        .boot
                        .max(machine.disconnected.unwrap_or_default())
                        + 10_000,
                );
                if scope.now >= until {
                    return Ok(ToolReply::Offline {
                        code: "machine_offline",
                        last_seen_at: machine.last_seen,
                    });
                }
                let delay = (until - scope.now).min(100);
                scope.tx.rollback().await?;
                tokio::time::sleep(std::time::Duration::from_millis(delay as u64)).await;
                continue;
            }
        }
        break (scope, limited);
    };
    let receipt = match tool {
        Tool::NotifyWhenOnline { note, issue_id } => {
            scope.notify(request_id, note, issue_id).await?
        }
        Tool::ListIssues { before } => {
            let query = IssueQuery {
                before,
                department_id: None,
            };
            return Ok(ToolReply::Issues(scope.list_issues(query).await?));
        }
        Tool::ReadIssue {
            issue_id,
            stream,
            messages_before,
            attempts_before,
            activity_before,
        } => {
            let query = ThreadQuery {
                stream,
                messages_before,
                attempts_before,
                activity_before,
            };
            return Ok(ToolReply::Issue(Box::new(
                scope.issue_detail(issue_id, query).await?,
            )));
        }
        Tool::CreateIssue { title, body } => scope.create_issue(None, &title, &body).await?,
        Tool::StartIssue { issue_id } => scope.start_issue(issue_id, false).await?,
        Tool::MessageWorker { issue_id, body } => {
            scope.agent_call(Some(issue_id), &body, limited).await?
        }
        Tool::AskCoordinator { body } => scope.agent_call(None, &body, limited).await?,
        Tool::Comment { issue_id, body } => {
            scope
                .comment(issue_id, &body, Some(MessageStream::Comments), true)
                .await?
        }
        Tool::SetStatus { issue_id, status } => scope.set_status(issue_id, status).await?,
        Tool::StopRun { target_run_id } => scope.stop_run(target_run_id).await?,
        Tool::RequestReview { issue_id } => scope.request_review(issue_id).await?,
    };
    scope.commit(receipt).await.map(reply)
}
