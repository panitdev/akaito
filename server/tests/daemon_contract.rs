use akaito_server::{
    daemon::api::{
        ApprovalQuery, ApprovalView, Decision, DecisionInput, Empty, EventPage, EventView,
        EventsQuery, MachineStatus, MachineView, Outcome, PAGE_SIZE, Page, PageQuery, PairingCode,
        ProgressEvent, RecordedDecision, RepositoryView, Revocation, mutation,
    },
    product::departments::Runtime,
};
use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{FromRequest, Query, rejection::QueryRejection},
    http::{HeaderMap, Request, StatusCode},
    response::IntoResponse,
};
use pyratite::{Identity, IdentityId, IdentityState, Username};
use serde::de::DeserializeOwned;
use serde_json::{from_str, json, to_value};
use uuid::Uuid;

const ID: &str = "79938bf2-3280-4cdb-a342-bac36ffabb7a";
const OTHER: &str = "5061ea76-d981-4b9d-a02a-c999493de506";

#[test]
fn post_bodies_only_accept_the_documented_objects() {
    assert_eq!(Json::<Empty>::from_bytes(b"{}").unwrap().0, Empty {});
    for body in ["[]", "null", r#"{"code":"choose"}"#, r#"{"actor_id":null}"#] {
        assert!(
            Json::<Empty>::from_bytes(body.as_bytes()).is_err(),
            "{body}"
        );
    }
    for (raw, decision) in [
        (r#"{"decision":"allow_once"}"#, Decision::AllowOnce),
        (r#"{"decision":"deny"}"#, Decision::Deny),
    ] {
        let Json(input) = Json::<DecisionInput>::from_bytes(raw.as_bytes()).unwrap();
        assert_eq!(input.decision, decision);
        assert_eq!(serde_json::to_string(&input).unwrap(), raw);
    }
    for raw in [
        "{}",
        "null",
        r#"["allow_once"]"#,
        r#"{"decision":null}"#,
        r#"{"decision":true}"#,
        r#"{"decision":{"deny":null}}"#,
        r#"{"decision":"AllowOnce"}"#,
        r#"{"decision":"allow"}"#,
        r#"{"decision":"expired"}"#,
        r#"{"decision":"canceled"}"#,
        r#"{"decision":"allow_once","decided_by":"owner"}"#,
        r#"{"decision":"allow_once","allowed":true}"#,
        r#"{"decision":"deny","actor_id":null}"#,
        r#"{"decision":"allow_once","decision":"deny"}"#,
        r#"{"decision":"deny","decisi\u006fn":"deny"}"#,
    ] {
        let err = Json::<DecisionInput>::from_bytes(raw.as_bytes()).expect_err(raw);
        assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY, "{raw}");
    }
}

fn query<T: DeserializeOwned>(params: &str) -> Result<Query<T>, QueryRejection> {
    Query::try_from_uri(&format!("/?{params}").parse().unwrap())
}

#[test]
fn machine_and_approval_pages_take_only_their_own_uuid_filters() {
    assert_eq!(PAGE_SIZE, 50);
    assert!(query::<PageQuery>("").unwrap().before.is_none());
    assert_eq!(
        query::<ApprovalQuery>("").unwrap().0,
        ApprovalQuery {
            before: None,
            run_id: None
        }
    );
    let before = Some(Uuid::parse_str(ID).unwrap());
    let run_id = Some(Uuid::parse_str(OTHER).unwrap());
    let page = format!("before={ID}");
    let filter = format!("run_id={OTHER}");
    assert_eq!(query::<PageQuery>(&page).unwrap().before, before);
    assert!(query::<PageQuery>(&filter).is_err());
    assert_eq!(query::<ApprovalQuery>(&filter).unwrap().run_id, run_id);
    assert_eq!(
        query::<ApprovalQuery>(&format!("{page}&{filter}"))
            .unwrap()
            .0,
        ApprovalQuery { before, run_id }
    );
    for params in [
        "before=",
        "before=invalid",
        "limit=500",
        "actor_id=owner",
        &format!("{page}&before={OTHER}"),
        &format!("{page}&b%65fore={ID}"),
    ] {
        assert!(query::<PageQuery>(params).is_err(), "{params}");
        assert!(query::<ApprovalQuery>(params).is_err(), "{params}");
    }
    for params in ["run_id=", "run_id=null", &format!("{filter}&{filter}")] {
        assert!(query::<ApprovalQuery>(params).is_err(), "{params}");
    }
    assert!(from_str::<PageQuery>("[null]").is_err());
    assert!(from_str::<ApprovalQuery>("[null,null]").is_err());
}

#[test]
fn progress_cursor_defaults_to_zero_and_fits_a_nonnegative_i64() {
    assert_eq!(query::<EventsQuery>("").unwrap().after, 0);
    for after in [0, 42, i64::MAX] {
        assert_eq!(
            query::<EventsQuery>(&format!("after={after}"))
                .unwrap()
                .after,
            after
        );
    }
    for params in [
        "after=",
        "after=-1",
        "after=9223372036854775808",
        "after=1.0",
        "after=0&after=0",
        "after=1&limit=2",
        "before=1",
    ] {
        assert!(query::<EventsQuery>(params).is_err(), "{params}");
    }
    assert!(from_str::<EventsQuery>("[0]").is_err());
}

#[tokio::test]
async fn mutations_require_the_original_identity_and_distinguish_transport_errors() {
    const EXPECTED: &str = "x-akaito-expected-identity";
    let identity = Identity::new(
        IdentityId::new(),
        Uuid::new_v4(),
        Username::new("mina").unwrap(),
        "미나".into(),
        None,
        IdentityState::Active,
    );
    let owner = identity.id.to_string();
    for values in [vec![], vec![ID], vec![&owner[..], &owner[..]]] {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(EXPECTED, value.parse().unwrap());
        }
        let response = mutation(&headers, &identity, query(""), Ok(Json(Empty {})))
            .map(Json)
            .into_response();
        assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);
    }
    let json: &[&str] = &["application/json"];
    for (params, content_types, raw, status) in [
        ("", json, "{}", 200),
        ("", &["Application/JSON"], "{}", 200),
        ("", &["application/json; charset=utf-8"], "{}", 200),
        ("", &[], "{}", 415),
        ("", &["text/plain"], "{}", 415),
        ("", &["application/problem+json"], "{}", 415),
        ("", &["application/json; broken"], "{}", 415),
        ("", &["application/json", "application/json"], "{}", 415),
        ("", &["application/json", "text/plain"], "{}", 415),
        ("actor_id=x", json, "{}", 422),
        ("", json, r#"{"secret":"hidden"}"#, 422),
        ("", json, "{", 400),
        ("", json, &" ".repeat(2 * 1024 * 1024 + 1), 413),
    ] {
        let mut request = Request::post("/").header(EXPECTED, &owner);
        for &value in content_types {
            request = request.header("content-type", value);
        }
        let request = request.body(Body::from(raw.to_owned())).unwrap();
        let headers = request.headers().clone();
        let body = Json::<Empty>::from_request(request, &()).await;
        let response = mutation(&headers, &identity, query(params), body)
            .map(Json)
            .into_response();
        assert_eq!(response.status().as_u16(), status, "{content_types:?}");
        let bytes = to_bytes(response.into_body(), 128).await.unwrap();
        match status {
            200 => assert_eq!(bytes, "{}"),
            422 => assert_eq!(bytes, r#"{"code":"invalid_input"}"#),
            _ => assert!(bytes.is_empty()),
        }
    }
}

#[test]
fn machine_and_repository_pages_exclude_credentials_and_local_paths() {
    let pairing = PairingCode {
        code: "TEST-CODE".into(),
        expires_at: 600_000,
    };
    assert_eq!(
        to_value(pairing).unwrap(),
        json!({"code":"TEST-CODE","expires_at":600_000})
    );
    let revoked = Revocation {
        id: ID.into(),
        revoked_at: 30,
    };
    assert_eq!(to_value(revoked).unwrap(), json!({"id":ID,"revoked_at":30}));
    let machine = MachineView {
        id: ID.into(),
        name: "내 컴퓨터".into(),
        paired_at: 10,
        last_seen_at: Some(20),
        revoked_at: None,
        status: MachineStatus::Online,
        runtimes: vec![Runtime::Fake, Runtime::Codex, Runtime::OpenCode],
        repositories: vec![RepositoryView {
            id: OTHER.into(),
            name: "orders".into(),
            default_branch: Some("main".into()),
        }],
        repositories_next_before: Some(OTHER.into()),
    };
    let machines = Page {
        items: vec![machine],
        next_before: Some(ID.into()),
    };
    assert_eq!(
        to_value(machines).unwrap(),
        json!({
            "items": [{
                "id": ID,"name":"내 컴퓨터","paired_at":10,"last_seen_at":20,"revoked_at":null,
                "status":"online","runtimes":["fake","codex","opencode"],
                "repositories":[{"id":OTHER,"name":"orders","default_branch":"main"}],
                "repositories_next_before":OTHER
            }],
            "next_before":ID
        })
    );
    let repositories = Page {
        items: vec![RepositoryView {
            id: OTHER.into(),
            name: "orders".into(),
            default_branch: None,
        }],
        next_before: None,
    };
    assert_eq!(
        to_value(repositories).unwrap(),
        json!({
            "items":[{"id":OTHER,"name":"orders","default_branch":null}],"next_before":null
        })
    );
    assert_eq!(
        to_value([MachineStatus::Offline, MachineStatus::Revoked]).unwrap(),
        json!(["offline", "revoked"])
    );
}

#[test]
fn approval_pages_and_decisions_share_the_public_record() {
    let mut approval = ApprovalView {
        id: ID.into(),
        run_id: OTHER.into(),
        issue_id: None,
        department_id: ID.into(),
        actor_id: OTHER.into(),
        kind: "command".into(),
        summary: "테스트 실행".into(),
        created_at: 1,
        expires_at: 50,
        decision: None,
        decided_by: None,
        decided_at: None,
        withdrawn_at: None,
        responded_at: None,
        allowed: None,
    };
    let mut expected = json!({
        "id":ID, "run_id":OTHER, "issue_id":null, "department_id":ID, "actor_id":OTHER,
        "kind":"command", "summary":"테스트 실행", "created_at":1, "expires_at":50,
        "decision":null, "decided_by":null, "decided_at":null, "withdrawn_at":null, "responded_at":null, "allowed":null
    });
    let page = Page {
        items: vec![&approval],
        next_before: None,
    };
    assert_eq!(
        to_value(page).unwrap(),
        json!({"items":[expected],"next_before":null})
    );
    approval.decision = Some(RecordedDecision::AllowOnce);
    approval.decided_by = Some(ID.into());
    approval.decided_at = Some(2);
    expected["decision"] = json!("allow_once");
    expected["decided_by"] = json!(ID);
    expected["decided_at"] = json!(2);
    assert_eq!(to_value(&approval).unwrap(), expected);
    approval.responded_at = Some(3);
    expected["responded_at"] = json!(3);
    for allowed in [None, Some(false), Some(true)] {
        approval.allowed = allowed;
        expected["allowed"] = json!(allowed);
        assert_eq!(to_value(&approval).unwrap(), expected);
    }
    assert_eq!(
        to_value([
            RecordedDecision::Deny,
            RecordedDecision::Expired,
            RecordedDecision::Canceled
        ])
        .unwrap(),
        json!(["deny", "expired", "canceled"])
    );
}

#[test]
fn progress_allows_only_display_fields_for_every_event_and_terminal_outcome() {
    let events = [
        ProgressEvent::TurnStarted {
            history_lost: true,
            can_steer: false,
        },
        ProgressEvent::TextDelta {
            text: "확인\n".into(),
        },
        ProgressEvent::ToolStarted {
            name: "read".into(),
            summary: "Reading".into(),
        },
        ProgressEvent::ToolUpdated {
            summary: "Parsed".into(),
        },
        ProgressEvent::ToolFinished {
            summary: "Ready".into(),
        },
        ProgressEvent::RequestPending {
            approval_id: ID.into(),
            kind: "command".into(),
            summary: "Run tests".into(),
            expires_at: 100,
        },
        ProgressEvent::RequestWithdrawn {
            approval_id: ID.into(),
        },
        ProgressEvent::Usage {
            input_tokens: 0,
            output_tokens: 12,
        },
        ProgressEvent::TurnFinished {
            outcome: Outcome::Succeeded,
        },
        ProgressEvent::RuntimeDisconnected {
            proven_stopped: false,
        },
    ];
    let expected = [
        json!({"type":"turn_started","history_lost":true,"can_steer":false}),
        json!({"type":"text_delta","text":"확인\n"}),
        json!({"type":"tool_started","name":"read","summary":"Reading"}),
        json!({"type":"tool_updated","summary":"Parsed"}),
        json!({"type":"tool_finished","summary":"Ready"}),
        json!({"type":"request_pending","approval_id":ID,"kind":"command","summary":"Run tests","expires_at":100}),
        json!({"type":"request_withdrawn","approval_id":ID}),
        json!({"type":"usage","input_tokens":0,"output_tokens":12}),
        json!({"type":"turn_finished","outcome":"succeeded"}),
        json!({"type":"runtime_disconnected","proven_stopped":false}),
    ];
    for (event, expected) in events.into_iter().zip(expected) {
        let page = EventPage {
            items: vec![EventView {
                seq: 7,
                created_at: 10,
                event,
            }],
            next_after: 7,
        };
        assert_eq!(
            to_value(page).unwrap(),
            json!({
                "items":[{"seq":7,"created_at":10,"event":expected}],"next_after":7
            })
        );
    }
    assert_eq!(
        to_value([
            Outcome::Failed,
            Outcome::Canceled,
            Outcome::Interrupted,
            Outcome::Unknown
        ])
        .unwrap(),
        json!(["failed", "canceled", "interrupted", "unknown"])
    );
}
