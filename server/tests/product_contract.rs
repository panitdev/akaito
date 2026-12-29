use akaito_server::product::{
    ErrorBody, ErrorCode, HumanAction, Receipt, Tool,
    departments::{DepartmentSettings, Runtime},
    issues::IssueStatus,
    runs::{Delivery, RunStatus},
    views::{DepartmentQuery, IssueQuery, ThreadQuery},
};
use axum::{
    Json,
    body::Body,
    extract::{FromRequest, Query},
    http::{Request, StatusCode},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_str, from_value, json, to_value};
use sqlx::{Connection, SqliteConnection};
use uuid::Uuid;

const ID: &str = "79938bf2-3280-4cdb-a342-bac36ffabb7a";
const OTHER: &str = "5061ea76-d981-4b9d-a02a-c999493de506";

fn settings() -> Value {
    json!({"name":"개발","coordinator_name":null,"repository_id":ID,"runtime":"opencode","run_limit":2})
}

fn round_trip<T: DeserializeOwned + Serialize + std::fmt::Debug + Eq>(input: &Value) {
    let parsed = from_str::<T>(&input.to_string()).unwrap();
    let output = to_value(&parsed).unwrap();
    assert_eq!(from_value::<T>(output.clone()).unwrap(), parsed);
    for (key, value) in input.as_object().unwrap() {
        assert_eq!(output[key], *value, "{input}");
    }
}

#[test]
fn human_actions_have_explicit_targets_and_safe_defaults() {
    for action in [
        json!({"action":"create_department","settings":settings()}),
        json!({"action":"update_department","department_id":ID,"settings":settings()}),
        json!({"action":"save_department","department_id":ID,"settings":settings(),"expected_settings":settings()}),
        json!({"action":"start_fresh","issue_id":ID,"expected_worker_id":OTHER}),
        json!({"action":"mark_done","issue_id":ID,"reviewed_run_id":OTHER}),
        json!({"action":"mark_done","issue_id":ID,"reviewed_run_id":null}),
        json!({"action":"chat","department_id":ID,"body":"  🚀 @개발\r\n\t확인해 주세요. "}),
        json!({"action":"create_issue","department_id":ID,"title":"Test","body":"","origin_message_id":OTHER}),
        json!({"action":"comment","issue_id":ID,"body":"@Tansy 진행해 주세요."}),
        json!({"action":"thread_comment","issue_id":ID,"body":"@Tansy 확인용"}),
        json!({"action":"comment","issue_id":ID,"body":"go","stream":"log"}),
        json!({"action":"thread_comment","issue_id":ID,"body":"memo","stream":"comments"}),
        json!({"action":"start_issue","issue_id":ID,"fresh":true}),
        json!({"action":"set_status","issue_id":ID,"status":"in_review"}),
        json!({"action":"stop_run","target_run_id":ID}),
    ] {
        round_trip::<HumanAction>(&action);
        assert!(from_value::<Tool>(action.clone()).is_err());
        for key in [
            "actor_id",
            "name",
            "initiated_by",
            "run_id",
            "workspace_id",
            "request_id",
            "approval",
        ] {
            let mut forged = action.clone();
            forged[key] = json!(ID);
            assert!(
                from_value::<HumanAction>(forged.clone()).is_err(),
                "{forged}"
            );
        }
    }
    let start = from_value::<HumanAction>(json!({"action":"start_issue","issue_id":ID})).unwrap();
    assert!(matches!(
        start,
        HumanAction::StartIssue { fresh: false, .. }
    ));
}

#[test]
fn omitted_stream_preserves_legacy_receipt_bytes_and_explicit_streams_are_strict() {
    for action in ["comment", "thread_comment"] {
        let legacy = format!(r#"{{"action":"{action}","issue_id":"{ID}","body":"hello"}}"#);
        let parsed = from_str::<HumanAction>(&legacy).unwrap();
        assert_eq!(serde_json::to_string(&parsed).unwrap(), legacy);
        for invalid in [json!("other"), json!({"log":null}), Value::Null, json!(1)] {
            let input = json!({"action":action,"issue_id":ID,"body":"hello","stream":invalid});
            assert!(from_value::<HumanAction>(input).is_err());
        }
    }
}

#[test]
fn tools_cannot_choose_authority_or_impersonate_a_person() {
    for tool in [
        json!({"tool":"list_issues"}),
        json!({"tool":"read_issue","issue_id":ID,"messages_before":OTHER}),
        json!({"tool":"create_issue","title":"열기","body":""}),
        json!({"tool":"start_issue","issue_id":ID}),
        json!({"tool":"message_worker","issue_id":ID,"body":"작업"}),
        json!({"tool":"comment","issue_id":ID,"body":"working"}),
        json!({"tool":"set_status","issue_id":ID,"status":"done"}),
        json!({"tool":"stop_run","target_run_id":ID}),
        json!({"tool":"ask_coordinator","body":"질문"}),
        json!({"tool":"request_review","issue_id":ID}),
    ] {
        round_trip::<Tool>(&tool);
        assert!(from_value::<HumanAction>(tool.clone()).is_err());
        for key in [
            "id",
            "name",
            "actor",
            "actor_name",
            "actor_id",
            "initiated_by",
            "opened_by",
            "workspace_id",
            "department_id",
            "run_id",
            "caller_run_id",
            "parent_run_id",
            "request_id",
            "credential",
            "origin_message_id",
            "fresh",
            "approval",
            "mentions",
            "metadata",
        ] {
            let mut forged = tool.clone();
            forged[key] = json!(ID);
            assert!(from_value::<Tool>(forged.clone()).is_err(), "{forged}");
        }
    }
    for forged in [
        json!({"tool":"ask_coordinator","body":"  "}),
        json!({"tool":"ask_coordinator","body":"?","issue_id":OTHER}),
        json!({"tool":"ask_coordinator","body":"?","target_actor_id":OTHER}),
        json!({"tool":"chat","body":"x"}),
        json!({"tool":"message_worker","issue_id":ID,"body":"  "}),
        json!({"tool":"message_worker","issue_id":ID,"body":"x","stream":"log"}),
        json!({"tool":"start_issue","issue_id":ID,"fresh":false}),
        json!({"tool":"create_issue","issue_id":ID,"title":"x","body":"x"}),
        json!({"tool":"request_review","issue_id":ID,"status":"done"}),
        json!({"tool":"stop_run","run_id":ID}),
        json!({"tool":"set_status","issue_id":ID,"status":{"done":null}}),
        json!({"tool":"comment","issue_id":ID,"body":"x","stream":"log"}),
        json!({"tool":"comment","issue_id":ID,"body":"x","metadata":{"actor_id":OTHER}}),
    ] {
        assert!(from_value::<Tool>(forged.clone()).is_err(), "{forged}");
    }
}

#[tokio::test]
async fn reject_duplicate_keys_and_positional_json_at_the_extractor() {
    for raw in [
        format!(r#"["comment","{ID}","hello"]"#),
        format!(r#"{{"action":"chat","department_id":"{ID}","body":"a","body":"b"}}"#),
        format!(r#"{{"action":"chat","action":"chat","department_id":"{ID}","body":"a"}}"#),
        format!(r#"{{"action":"create_department","settings":["Team",null,"{ID}","fake",2]}}"#),
        format!(
            r#"{{"action":"create_department","settings":{{"name":"A","name":"B","repository_id":"{ID}","runtime":"fake"}}}}"#
        ),
        format!(r#"{{"action":"start_issue","issue_id":"{ID}","issue_id":"{OTHER}"}}"#),
        json!({"action":2,"department_id":ID,"body":"x"}).to_string(),
        json!({"action":"update_department","department_id":ID,"settings":["Team",null,ID,"fake",2]}).to_string(),
        json!({"action":"comment","issue_id":vec![0;16],"body":"hello"}).to_string(),
        json!({"action":"comment","issue_id":ID,"body":"hello","actor_id":OTHER}).to_string(),
        json!({"action":"set_status","issue_id":ID,"status":"running"}).to_string(),
        json!({"action":"start_issue","issue_id":ID,"fresh":null}).to_string(),
        json!({"action":"mark_done","issue_id":ID}).to_string(),
        json!({"action":"start_fresh","issue_id":ID}).to_string(),
        json!({"action":"save_department","department_id":ID,"settings":settings()}).to_string(),
        json!({"action":"create_issue","department_id":ID,"title":"Incomplete"}).to_string(),
        json!({"action":"chat","department_id":"missing","body":"x"}).to_string(),
        json!({"action":"chat","department_id":ID,"body":{"text":"x"}}).to_string(),
    ] {
        let request = Request::post("/")
            .header("content-type", "application/json")
            .body(Body::from(raw.clone()))
            .unwrap();
        let error = Json::<HumanAction>::from_request(request, &())
            .await
            .expect_err(&raw);
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY, "{raw}");
    }
    for raw in [
        r#"["list_issues",null]"#.to_owned(),
        format!(r#"["comment","{ID}","x"]"#),
        format!(r#"{{"tool":"comment","issue_id":"{ID}","body":"a","body":"b"}}"#),
        r#"{"tool":"list_issues","tool":"list_issues"}"#.to_owned(),
        r#"{"tool":"list_issues","before":null,"before":null}"#.to_owned(),
    ] {
        assert!(from_str::<Tool>(&raw).is_err(), "{raw}");
    }
}

#[test]
fn settings_are_a_single_strict_object() {
    let defaults = from_value::<DepartmentSettings>(settings()).unwrap();
    assert_eq!(defaults.run_limit.get(), 2);
    assert_eq!(defaults.runtime, Runtime::OpenCode);
    for key in ["coordinator_name", "run_limit"] {
        let mut missing = settings();
        missing.as_object_mut().unwrap().remove(key);
        let create = json!({"action":"create_department","settings":missing});
        assert_eq!(
            from_value::<HumanAction>(create).unwrap(),
            HumanAction::CreateDepartment {
                settings: from_value(settings()).unwrap()
            }
        );
        let update = json!({"action":"update_department","department_id":ID,"settings":missing});
        assert!(from_value::<HumanAction>(update).is_err(), "{key}");
    }
    for value in [Value::Null, json!(" \u{3000} ")] {
        let mut input = settings();
        input["coordinator_name"] = value;
        assert_eq!(
            from_value::<DepartmentSettings>(input.clone()).unwrap(),
            defaults
        );
        let update = json!({"action":"update_department","department_id":ID,"settings":input});
        let HumanAction::UpdateDepartment { settings, .. } = from_value(update).unwrap() else {
            unreachable!()
        };
        assert_eq!(settings, defaults);
    }
    let mut input = settings();
    input["coordinator_name"] = json!("  리드  ");
    input["run_limit"] = json!(255);
    let edited = from_value::<DepartmentSettings>(input).unwrap();
    assert_eq!(edited.coordinator_name.as_deref(), Some("리드"));
    assert_eq!(edited.run_limit.get(), 255);
    let update = json!({"action":"update_department","department_id":ID,"settings":edited});
    round_trip::<HumanAction>(&update);
    let HumanAction::UpdateDepartment {
        settings: replacement,
        ..
    } = from_value(update).unwrap()
    else {
        unreachable!()
    };
    assert_eq!(replacement, edited);
    assert!(from_value::<DepartmentSettings>(json!(["Team", null, ID, "fake", 2])).is_err());
    for (field, invalid) in [
        ("name", json!("  ")),
        ("name", json!("x\ny")),
        ("coordinator_name", json!("가".repeat(121))),
        ("actor_id", json!(ID)),
        ("name_overridden", json!(true)),
        ("daemon_id", json!(OTHER)),
        ("runtime", json!("open_code")),
        ("runtime", json!({"opencode":null})),
        ("run_limit", json!(-1)),
        ("run_limit", json!(0)),
        ("run_limit", json!(256)),
        ("run_limit", json!(1.5)),
        ("run_limit", json!("2")),
    ] {
        let mut settings = settings();
        settings[field] = invalid;
        let action = json!({"action":"update_department","department_id":ID,"settings":settings});
        assert!(
            from_value::<DepartmentSettings>(settings).is_err(),
            "{field}"
        );
        assert!(
            from_value::<HumanAction>(action.clone()).is_err(),
            "{action}"
        );
    }
}

#[test]
fn bound_unicode_text_and_preserve_the_original_message() {
    for value in [
        "",
        "\u{3000}",
        "line\nbreak",
        "line\u{2028}break",
        &"가".repeat(241),
    ] {
        let bad = json!({"tool":"create_issue","title":value,"body":""});
        assert!(from_value::<Tool>(bad).is_err());
    }
    for value in ["", " \n\t ", "bad\0", &"가".repeat(16_385)] {
        let bad = json!({"tool":"comment","issue_id":ID,"body":value});
        assert!(from_value::<Tool>(bad).is_err());
    }
    round_trip::<Tool>(
        &json!({"tool":"create_issue","title":"가".repeat(240),"body":"🦉".repeat(16_384)}),
    );
    round_trip::<HumanAction>(&json!({"action":"comment","issue_id":ID,"body":"  🦉 @개발 \r\n"}));
    let bad =
        json!({"action":"create_issue","department_id":ID,"title":"x","body":"x".repeat(16_385)});
    assert!(from_value::<HumanAction>(bad).is_err());
}

#[test]
fn axum_query_cursors_are_optional_and_scope_fields_are_explicit() {
    let plain = "/".parse().unwrap();
    assert!(
        Query::<DepartmentQuery>::try_from_uri(&plain)
            .unwrap()
            .before
            .is_none()
    );
    assert!(
        Query::<IssueQuery>::try_from_uri(&plain)
            .unwrap()
            .department_id
            .is_none()
    );
    assert!(
        Query::<ThreadQuery>::try_from_uri(&plain)
            .unwrap()
            .attempts_before
            .is_none()
    );
    let page = format!("/?before={ID}").parse().unwrap();
    let anchor = Uuid::parse_str(ID).unwrap();
    assert_eq!(
        Query::<DepartmentQuery>::try_from_uri(&page)
            .unwrap()
            .before,
        Some(anchor)
    );
    let list = format!("/?before={ID}&department_id={OTHER}")
        .parse()
        .unwrap();
    let issues = Query::<IssueQuery>::try_from_uri(&list).unwrap();
    assert_eq!(issues.before, Some(anchor));
    assert_eq!(issues.department_id.unwrap().to_string(), OTHER);
    assert!(Query::<DepartmentQuery>::try_from_uri(&list).is_err());
    let detail = format!("/?messages_before={ID}&attempts_before={OTHER}&activity_before={ID}")
        .parse()
        .unwrap();
    let thread = Query::<ThreadQuery>::try_from_uri(&detail).unwrap();
    assert_eq!(thread.messages_before, Some(anchor));
    assert_eq!(thread.attempts_before.unwrap().to_string(), OTHER);
    assert_eq!(thread.activity_before, Some(anchor));
    for query in [
        "before=bad",
        "before=",
        "limit=10000",
        "actor_id=caller",
        &format!("before={ID}&before={OTHER}"),
    ] {
        let uri = format!("/?{query}").parse().unwrap();
        assert!(Query::<DepartmentQuery>::try_from_uri(&uri).is_err());
        assert!(Query::<IssueQuery>::try_from_uri(&uri).is_err());
    }
    for query in [
        "activity_before=0",
        "messages_before=",
        "stream=all",
        "stream=log&stream=comments",
        &format!("attempts_before={ID}&attempts_before={ID}"),
    ] {
        assert!(
            Query::<ThreadQuery>::try_from_uri(&format!("/?{query}").parse().unwrap()).is_err()
        );
    }
}

#[test]
fn receipts_and_errors_expose_only_public_fields() {
    let receipt = Receipt {
        department_id: ID.into(),
        issue_id: None,
        message_id: Some(OTHER.into()),
        run_id: None,
        delivery: Some(Delivery::Queued),
    };
    let output = json!({"department_id":ID,"issue_id":null,"message_id":OTHER,"run_id":null,"delivery":"queued"});
    assert_eq!(to_value(&receipt).unwrap(), output);
    assert_eq!(from_value::<Receipt>(output).unwrap(), receipt);
    for (code, key) in [
        (ErrorCode::DepartmentNameTaken, "department_name_taken"),
        (ErrorCode::ActorNameTaken, "actor_name_taken"),
        (ErrorCode::IdempotencyConflict, "idempotency_conflict"),
        (ErrorCode::RunActive, "run_active"),
        (ErrorCode::RunUnknown, "run_unknown"),
        (ErrorCode::IssueLimitReached, "issue_limit_reached"),
    ] {
        assert_eq!(code.status(), StatusCode::CONFLICT);
        assert_eq!(to_value(ErrorBody { code }).unwrap(), json!({"code":key}));
    }
    assert_eq!(
        to_value(ErrorBody {
            code: ErrorCode::Internal
        })
        .unwrap(),
        json!({"code":"internal"})
    );
}

#[tokio::test]
async fn sqlite_and_json_use_the_same_status_and_runtime_names() {
    let mut db = SqliteConnection::connect("sqlite::memory:").await.unwrap();
    let decoded: (Runtime, IssueStatus, RunStatus) =
        sqlx::query_as("SELECT 'opencode', 'in_progress', 'waiting_approval'")
            .fetch_one(&mut db)
            .await
            .unwrap();
    assert_eq!(
        decoded,
        (
            Runtime::OpenCode,
            IssueStatus::InProgress,
            RunStatus::WaitingApproval
        )
    );
    let encoded: (String, String, String) = sqlx::query_as("SELECT ?, ?, ?")
        .bind(decoded.0)
        .bind(decoded.1)
        .bind(decoded.2)
        .fetch_one(&mut db)
        .await
        .unwrap();
    let expected = json!(["opencode", "in_progress", "waiting_approval"]);
    assert_eq!(to_value(decoded).unwrap(), expected);
    assert_eq!(to_value(encoded).unwrap(), expected);
}
