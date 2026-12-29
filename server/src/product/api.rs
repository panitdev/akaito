use axum::{
    Extension, Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response,
    routing::{get, post},
};
use pyratite::Identity;
use sqlx::SqlitePool;
use uuid::Uuid;

use super::{
    ErrorCode, HumanAction, Receipt, dispatch,
    scope::Scope,
    views::{
        CallQuery, CallView, CandidateQuery, DepartmentDetail, DepartmentQuery, DepartmentView,
        IssueDetail, IssueQuery, IssueView, Page, ThreadQuery,
    },
};
use crate::workspace::expected_owner;

pub(crate) fn routes() -> Router<SqlitePool> {
    Router::new()
        .merge(super::builtin::routes())
        .route("/actions", post(action))
        .route("/departments", get(departments))
        .route("/departments/{id}", get(department))
        .route("/departments/{id}/calls", get(calls))
        .route("/issues", get(issues))
        .route("/issues/{id}", get(issue))
        .route("/issues/{id}/candidates", get(candidates))
}

type Ids<T> = Result<Path<T>, PathRejection>;
type Params<T> = Result<Query<T>, QueryRejection>;

async fn action(
    Extension(master): Extension<super::builtin::Keys>,
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<Uuid>,
    headers: HeaderMap,
    body: Result<Json<HumanAction>, JsonRejection>,
) -> response::Result<Json<Receipt>> {
    expected_owner(&headers, &identity)?;
    let Path(workspace_id) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let mut keys = headers.get_all("idempotency-key").iter();
    let (Some(key), None) = (keys.next(), keys.next()) else {
        return Err(ErrorCode::InvalidInput.into());
    };
    let key = Uuid::try_parse_ascii(key.as_bytes()).map_err(|_| ErrorCode::InvalidInput)?;
    let action = match body {
        Ok(Json(action)) => action,
        Err(error) if error.status() == StatusCode::UNPROCESSABLE_ENTITY => {
            return Err(ErrorCode::InvalidInput.into());
        }
        Err(error) => return Err(error.status().into()),
    };
    if let HumanAction::CreateDepartment { settings }
    | HumanAction::UpdateDepartment { settings, .. }
    | HumanAction::SaveDepartment { settings, .. } = &action
        && matches!(settings.coordinator, Some(Some(_)))
        && !master.enabled()
    {
        return Err(ErrorCode::Forbidden.into());
    }
    Ok(Json(
        dispatch::human(&pool, identity.id, workspace_id, key, action).await?,
    ))
}

async fn departments(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<Uuid>,
    params: Params<DepartmentQuery>,
) -> Result<Json<Page<DepartmentView>>, ErrorCode> {
    let Path(workspace_id) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut scope = Scope::owner_read(&pool, identity.id, workspace_id).await?;
    scope.list_departments(query).await.map(Json)
}

async fn department(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    params: Params<ThreadQuery>,
) -> Result<Json<DepartmentDetail>, ErrorCode> {
    let Path((workspace_id, id)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut scope = Scope::owner_read(&pool, identity.id, workspace_id).await?;
    scope.department_detail(id, query).await.map(Json)
}

async fn calls(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    params: Params<CallQuery>,
) -> Result<Json<Page<CallView>>, ErrorCode> {
    let Path((workspace_id, id)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut scope = Scope::owner_read(&pool, identity.id, workspace_id).await?;
    scope.department_calls(id, query).await.map(Json)
}

async fn issues(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<Uuid>,
    params: Params<IssueQuery>,
) -> Result<Json<Page<IssueView>>, ErrorCode> {
    let Path(workspace_id) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut scope = Scope::owner_read(&pool, identity.id, workspace_id).await?;
    scope.list_issues(query).await.map(Json)
}

async fn issue(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    params: Params<ThreadQuery>,
) -> Result<Json<IssueDetail>, ErrorCode> {
    let Path((workspace_id, id)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut scope = Scope::owner_read(&pool, identity.id, workspace_id).await?;
    scope.issue_detail(id, query).await.map(Json)
}

async fn candidates(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    params: Params<CandidateQuery>,
) -> Result<Json<Page<IssueView>>, ErrorCode> {
    let Path((workspace_id, id)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut scope = Scope::owner_read(&pool, identity.id, workspace_id).await?;
    scope.candidates(id, query).await.map(Json)
}
