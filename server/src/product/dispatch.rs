use pyratite::IdentityId;
use serde::Serialize;
use sqlx::SqlitePool;
use uuid::Uuid;

use super::{
    ErrorCode, HumanAction, Receipt, Tool,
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
        HumanAction::ThreadComment { issue_id, body } => {
            scope.comment(issue_id, &body, true).await?
        }
        HumanAction::Comment { issue_id, body } => scope.comment(issue_id, &body, false).await?,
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
    let mut scope = match Scope::agent(pool, credential, request_id, &tool).await? {
        Authorized::Execute(scope) => scope,
        Authorized::Replay(receipt) => return Ok(ToolReply::Receipt(receipt)),
    };
    let receipt = match tool {
        Tool::ListIssues { before } => {
            let query = IssueQuery {
                before,
                department_id: None,
            };
            return Ok(ToolReply::Issues(scope.list_issues(query).await?));
        }
        Tool::ReadIssue {
            issue_id,
            messages_before,
            attempts_before,
            activity_before,
        } => {
            let query = ThreadQuery {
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
        Tool::Comment { issue_id, body } => scope.comment(issue_id, &body, false).await?,
        Tool::SetStatus { issue_id, status } => scope.set_status(issue_id, status).await?,
        Tool::StopRun { target_run_id } => scope.stop_run(target_run_id).await?,
        Tool::RequestReview { issue_id } => scope.request_review(issue_id).await?,
    };
    scope.commit(receipt).await.map(ToolReply::Receipt)
}
