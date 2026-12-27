use akaito_protocol::{self as protocol, Checkout, Outcome, RuntimeEvent};
use akaito_server::{
    daemon::api::ProgressEvent,
    product::{ErrorCode, departments::Runtime, runs::RunStatus, views::ActorKind},
};
use serde_json::{Value, json, to_value};
use uuid::Uuid;

#[test]
fn link_preserves_all_product_error_codes() {
    use protocol::ErrorCode as LinkCode;

    for (code, expected) in [
        (ErrorCode::Unauthorized, LinkCode::Unauthorized),
        (ErrorCode::Forbidden, LinkCode::Forbidden),
        (ErrorCode::NotFound, LinkCode::NotFound),
        (ErrorCode::InvalidInput, LinkCode::InvalidInput),
        (
            ErrorCode::DepartmentNameTaken,
            LinkCode::DepartmentNameTaken,
        ),
        (ErrorCode::ActorNameTaken, LinkCode::ActorNameTaken),
        (
            ErrorCode::IdempotencyConflict,
            LinkCode::IdempotencyConflict,
        ),
        (ErrorCode::RunActive, LinkCode::RunActive),
        (ErrorCode::RunUnknown, LinkCode::RunUnknown),
        (ErrorCode::IssueLimitReached, LinkCode::IssueLimitReached),
        (ErrorCode::Internal, LinkCode::Internal),
    ] {
        assert_eq!(LinkCode::from(code), expected);
        assert_eq!(to_value(code).unwrap(), to_value(expected).unwrap());
    }
}

#[test]
fn link_preserves_all_run_states() {
    use protocol::RunStatus as LinkStatus;

    for (status, expected) in [
        (RunStatus::Queued, LinkStatus::Queued),
        (RunStatus::Starting, LinkStatus::Starting),
        (RunStatus::Running, LinkStatus::Running),
        (RunStatus::WaitingApproval, LinkStatus::WaitingApproval),
        (RunStatus::Canceling, LinkStatus::Canceling),
        (RunStatus::Succeeded, LinkStatus::Succeeded),
        (RunStatus::Failed, LinkStatus::Failed),
        (RunStatus::Canceled, LinkStatus::Canceled),
        (RunStatus::Interrupted, LinkStatus::Interrupted),
        (RunStatus::Unknown, LinkStatus::Unknown),
    ] {
        assert_eq!(LinkStatus::from(status), expected);
        assert_eq!(to_value(status).unwrap(), to_value(expected).unwrap());
    }
}

#[test]
fn runtimes_match_in_both_directions() {
    for (runtime, wire, name) in [
        (Runtime::Fake, protocol::Runtime::Fake, "fake"),
        (Runtime::Codex, protocol::Runtime::Codex, "codex"),
        (Runtime::OpenCode, protocol::Runtime::OpenCode, "opencode"),
    ] {
        assert_eq!(protocol::Runtime::from(runtime), wire);
        assert_eq!(Runtime::from(wire), runtime);
        assert_eq!(to_value(wire).unwrap(), name);
        assert_eq!(to_value(runtime).unwrap(), name);
    }
}

#[test]
fn link_preserves_all_recent_message_roles() {
    for (kind, expected) in [
        (ActorKind::Human, protocol::ActorKind::Human),
        (ActorKind::Coordinator, protocol::ActorKind::Coordinator),
        (ActorKind::Worker, protocol::ActorKind::Worker),
        (ActorKind::System, protocol::ActorKind::System),
    ] {
        assert_eq!(protocol::ActorKind::from(kind), expected);
        assert_eq!(to_value(kind).unwrap(), to_value(expected).unwrap());
    }
}

fn assert_progress(event: RuntimeEvent, expected: Value) {
    let progress = to_value(ProgressEvent::from(event)).unwrap();
    assert!(!progress.to_string().contains("PRIVATE"));
    assert_eq!(progress, expected);
}

#[test]
fn turn_outcomes_map_to_run_status_and_hide_results_and_stop_reasons() {
    for (outcome, status, name) in [
        (Outcome::Succeeded, RunStatus::Succeeded, "succeeded"),
        (Outcome::Failed, RunStatus::Failed, "failed"),
        (Outcome::Canceled, RunStatus::Canceled, "canceled"),
        (Outcome::Interrupted, RunStatus::Interrupted, "interrupted"),
        (Outcome::Unknown, RunStatus::Unknown, "unknown"),
    ] {
        assert_eq!(RunStatus::from(outcome), status);
        assert_progress(
            RuntimeEvent::TurnFinished {
                outcome,
                native_stop_reason: Some("PRIVATE runtime details".into()),
                result: "PRIVATE raw result".into(),
            },
            json!({"type":"turn_finished","outcome":name}),
        );
    }
}

#[test]
fn progress_omits_native_session_checkout_and_disconnect_details() {
    assert_progress(
        RuntimeEvent::TurnStarted {
            native_ref: Some("PRIVATE session".into()),
            history_lost: true,
            can_steer: false,
            checkout: Some(Checkout {
                base_revision: "PRIVATE-revision".into(),
                branch: "PRIVATE-branch".into(),
            }),
        },
        json!({"type":"turn_started","history_lost":true,"can_steer":false}),
    );
    assert_progress(
        RuntimeEvent::TurnStarted {
            native_ref: None,
            history_lost: false,
            can_steer: true,
            checkout: None,
        },
        json!({"type":"turn_started","history_lost":false,"can_steer":true}),
    );
    for proven_stopped in [true, false] {
        assert_progress(
            RuntimeEvent::RuntimeDisconnected {
                reason: "PRIVATE /local/path".into(),
                proven_stopped,
            },
            json!({"type":"runtime_disconnected","proven_stopped":proven_stopped}),
        );
    }
}

#[test]
fn progress_preserves_display_text_usage_and_approval_id_without_native_ids() {
    assert_progress(
        RuntimeEvent::TextDelta {
            text: "테스트 중\n".into(),
        },
        json!({"type":"text_delta","text":"테스트 중\n"}),
    );
    assert_progress(
        RuntimeEvent::ToolStarted {
            native_id: "PRIVATE start".into(),
            name: "read".into(),
            summary: "Reading".into(),
        },
        json!({"type":"tool_started","name":"read","summary":"Reading"}),
    );
    assert_progress(
        RuntimeEvent::ToolUpdated {
            native_id: "PRIVATE update".into(),
            summary: "Parsed".into(),
        },
        json!({"type":"tool_updated","summary":"Parsed"}),
    );
    assert_progress(
        RuntimeEvent::ToolFinished {
            native_id: "PRIVATE finish".into(),
            summary: "Done".into(),
        },
        json!({"type":"tool_finished","summary":"Done"}),
    );
    let id = "79938bf2-3280-4cdb-a342-bac36ffabb7a";
    assert_progress(
        RuntimeEvent::RequestPending {
            approval_id: Uuid::parse_str(id).unwrap(),
            native_id: "PRIVATE approval".into(),
            kind: "command".into(),
            summary: "테스트 실행".into(),
            expires_at: 1_800_000_000_000,
        },
        json!({
            "type":"request_pending","approval_id":id,"kind":"command",
            "summary":"테스트 실행","expires_at":1_800_000_000_000_i64
        }),
    );
    assert_progress(
        RuntimeEvent::Usage {
            input_tokens: i64::MAX,
            output_tokens: 0,
        },
        json!({"type":"usage","input_tokens":"9223372036854775807","output_tokens":0}),
    );
    assert_progress(
        RuntimeEvent::Usage {
            input_tokens: 9_007_199_254_740_991,
            output_tokens: 9_007_199_254_740_992,
        },
        json!({"type":"usage","input_tokens":9_007_199_254_740_991_i64,"output_tokens":"9007199254740992"}),
    );
}
