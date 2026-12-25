use akaito_server::{
    contract::{CreateWorkspace, Session, Workspace},
    open_database,
};
use axum::{
    Json,
    body::Body,
    extract::FromRequest,
    http::{Request, StatusCode},
};
use serde_json::json;
use sqlx::SqlitePool;
use tempfile::tempdir;
use uuid::Uuid;

async fn seed(pool: &SqlitePool, id: &str, owner: &str) {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
         VALUES (?, ?, '스튜디오', ?, ?)",
    )
    .bind(id)
    .bind(owner)
    .bind(format!("{id}-human"))
    .bind(format!("{id}-system"))
    .execute(&mut *tx)
    .await
    .unwrap();
    for kind in ["human", "system"] {
        sqlx::query(
            "INSERT INTO actor (workspace_id, id, kind, name, name_key) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(format!("{id}-{kind}"))
        .bind(kind)
        .bind(kind)
        .bind(kind)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn reopening_preserves_workspaces_and_enforces_foreign_keys_per_connection() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let pool = open_database(&path).await.unwrap();
    seed(&pool, "a", "mina").await;
    seed(&pool, "b", "mina").await;
    seed(&pool, "c", "jun").await;
    pool.close().await;

    let pool = open_database(&path).await.unwrap();
    let mut first = pool.acquire().await.unwrap();
    let mut second = pool.acquire().await.unwrap();
    for connection in [&mut first, &mut second] {
        let enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut **connection)
            .await
            .unwrap();
        assert_eq!(enabled, 1);
        let names: Vec<String> =
            sqlx::query_scalar("SELECT name FROM workspace WHERE owner_identity_id = 'mina'")
                .fetch_all(&mut **connection)
                .await
                .unwrap();
        assert_eq!(names, ["스튜디오", "스튜디오"]);
    }
}

#[tokio::test]
async fn rejects_other_workspaces_actors_even_for_the_same_owner_and_wrong_roles() {
    let dir = tempdir().unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    seed(&pool, "a", "mina").await;
    seed(&pool, "b", "mina").await;
    seed(&pool, "c", "jun").await;
    for statement in [
        "UPDATE workspace SET owner_actor_id = 'b-human' WHERE workspace_id = 'a'",
        "UPDATE workspace SET owner_actor_id = 'c-human' WHERE workspace_id = 'a'",
        "UPDATE workspace SET system_actor_id = 'c-system' WHERE workspace_id = 'a'",
        "UPDATE workspace SET owner_actor_id = 'a-system' WHERE workspace_id = 'a'",
        "UPDATE workspace SET system_actor_id = 'a-human' WHERE workspace_id = 'a'",
        "INSERT INTO actor (workspace_id, id, kind, name, name_key) VALUES ('missing','x','human','Mina','mina')",
        "INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
         VALUES ('empty', 'mina', 'Workspace', 'nobody', 'missing')",
    ] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        assert!(error.as_database_error().unwrap().is_foreign_key_violation(), "{statement}: {error}");
    }
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn ownership_and_actor_identity_are_stable() {
    let dir = tempdir().unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    seed(&pool, "a", "mina").await;
    for (statement, expected) in [
        (
            "UPDATE workspace SET owner_identity_id = 'jun'",
            "immutable_workspace_owner",
        ),
        (
            "UPDATE actor SET kind = 'system' WHERE id = 'a-human'",
            "immutable_actor_identity",
        ),
        (
            "UPDATE actor SET id = 'new' WHERE id = 'a-human'",
            "immutable_actor_identity",
        ),
        (
            "UPDATE actor SET workspace_id = 'other'",
            "immutable_actor_identity",
        ),
        (
            "DELETE FROM actor WHERE id = 'a-human'",
            "actor_deletion_forbidden",
        ),
        (
            "INSERT OR REPLACE INTO actor (workspace_id, id, kind, name, name_key) VALUES ('a','a-human','human','Jun','jun')",
            "actor_deletion_forbidden",
        ),
    ] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().message(),
            expected,
            "{statement}"
        );
    }

    // Even a matching change to the deferred parent reference cannot rekey an actor.
    let mut tx = pool.begin().await.unwrap();
    let changed =
        sqlx::query("UPDATE workspace SET owner_actor_id = 'new' WHERE workspace_id = 'a'")
            .execute(&mut *tx)
            .await
            .unwrap();
    assert_eq!(changed.rows_affected(), 1);
    let error =
        sqlx::query("UPDATE actor SET id = 'new' WHERE workspace_id = 'a' AND id = 'a-human'")
            .execute(&mut *tx)
            .await
            .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().message(),
        "immutable_actor_identity"
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn workspace_names_and_actor_kinds_are_constrained() {
    let dir = tempdir().unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    seed(&pool, "a", "mina").await;
    for statement in [
        "INSERT INTO actor (workspace_id, id, kind, name, name_key) VALUES ('a','h','human','Jun','jun')",
        "INSERT INTO actor (workspace_id, id, kind, name, name_key) VALUES ('a','s','system','Other','other')",
    ] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        assert!(
            error.as_database_error().unwrap().is_unique_violation(),
            "{statement}: {error}"
        );
    }
    for statement in [
        "INSERT INTO actor (workspace_id, id, kind, name, name_key) VALUES ('a','z','unknown','Mina','mina')",
        "UPDATE workspace SET name = '   '",
    ] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        assert!(
            error.as_database_error().unwrap().is_check_violation(),
            "{statement}: {error}"
        );
    }
}

#[tokio::test]
async fn only_a_valid_workspace_name_can_come_from_the_browser() {
    let parse = |body: String| {
        let request = Request::post("/api/workspaces")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        Json::<CreateWorkspace>::from_request(request, &())
    };
    let request = parse(json!({"name":"  한 글\u{3000}"}).to_string())
        .await
        .unwrap();
    assert_eq!(request.name, "한 글");
    assert!(
        parse(json!({"name":"가".repeat(120)}).to_string())
            .await
            .is_ok()
    );
    for body in [
        r#"["Studio"]"#.to_owned(),
        r#"{"name":"Studio","name":"Other"}"#.to_owned(),
        json!({}).to_string(),
        json!({"name":"\u{3000} "}).to_string(),
        json!({"name":"가".repeat(121)}).to_string(),
        json!({"name":"a\0b"}).to_string(),
        json!({"name":"a\nb"}).to_string(),
        json!({"name":"Studio","owner_identity_id":"jun"}).to_string(),
        json!({"name":"Studio","actor_id":"forged"}).to_string(),
    ] {
        assert_eq!(
            parse(body).await.unwrap_err().status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

#[test]
fn session_serializes_only_the_public_workspace_fields() {
    let identity_id = pyratite::IdentityId::new();
    let id = Uuid::new_v4().to_string();
    let actor_id = Uuid::new_v4().to_string();
    let session = Session {
        identity_id,
        name: "Mina".into(),
        workspaces: vec![Workspace {
            id: id.clone(),
            name: "Studio".into(),
            actor_id: actor_id.clone(),
        }],
    };
    assert_eq!(
        serde_json::to_value(session).unwrap(),
        json!({
            "identity_id":identity_id.to_string(), "name":"Mina",
            "workspaces":[{"id":id,"name":"Studio","actor_id":actor_id}]
        })
    );
}
