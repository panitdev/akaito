use akaito_protocol::{LocalCursor, Outcome, PAGE_SIZE, RuntimeEvent};
use akaito_server::product::{
    HumanAction, Receipt,
    departments::{DepartmentSettings, Runtime as ProductRuntime},
    dispatch::human,
};

use super::*;

async fn act(app: &Instance, machine: &Machine, action: HumanAction) -> Receipt {
    human(
        &app.pool,
        machine.ws.identity,
        machine.ws.workspace_id,
        Uuid::new_v4(),
        action,
    )
    .await
    .unwrap()
}

async fn department(app: &Instance, machine: &Machine, socket: &mut Socket) -> Uuid {
    let repository_id = Uuid::new_v4();
    assert!(request(socket, register(repository_id)).await == Server::Ack {});
    let settings = DepartmentSettings {
        name: "개발".into(),
        coordinator: None,
        coordinator_name: None,
        repository_id,
        runtime: ProductRuntime::Fake,
        run_limit: 1.try_into().unwrap(),
    };
    act(app, machine, HumanAction::CreateDepartment { settings })
        .await
        .department_id
        .parse()
        .unwrap()
}

async fn start(app: &Instance, machine: &Machine, socket: &mut Socket) -> (Uuid, Uuid) {
    let department_id = department(app, machine, socket).await;
    let chat = act(
        app,
        machine,
        HumanAction::Chat {
            department_id,
            body: "Start".into(),
        },
    )
    .await;
    let Server::Work {
        job: Job::Start(job),
    } = request(socket, poll()).await
    else {
        panic!("expected a start job");
    };
    let run_id = job.run_id;
    assert_eq!(chat.run_id.unwrap(), run_id.to_string());
    let ack = Client::StartAck {
        run_id,
        command_id: job.command_id,
        secret: Secret([7; 32]),
    };
    for _ in 0..2 {
        assert!(
            request(socket, ack.clone()).await
                == Server::Launch {
                    run_id,
                    launch: true
                }
        );
    }
    (department_id, run_id)
}

fn tool(run_id: Uuid, payload: &str) -> Client {
    Client::Tool {
        run_id,
        secret: Secret([7; 32]),
        request_id: Uuid::new_v4(),
        payload: payload.into(),
    }
}

fn started(run_id: Uuid) -> Client {
    Client::Event {
        run_id,
        seq: 1,
        event: RuntimeEvent::TurnStarted {
            native_ref: None,
            history_lost: false,
            can_steer: true,
            checkout: None,
        },
    }
}

fn ack(run_id: Uuid, cursor: i64) -> Server {
    Server::EventAck {
        run_id,
        cursor,
        turn_continues: false,
    }
}

#[tokio::test]
async fn tools_preserve_strict_input_and_reauthorize_replayed_calls_while_waiting_and_after_stop() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut socket = app.ready(&machine).await;
    let (department_id, run_id) = start(&app, &machine, &mut socket).await;
    assert!(request(&mut socket, started(run_id)).await == ack(run_id, 1));
    for invalid in [
        r#"{"tool":"list_issues","actor_id":"forged"}"#,
        r#"{"tool":"create_issue","title":"A","title":"B","body":""}"#,
    ] {
        denied(&mut socket, tool(run_id, invalid), Code::InvalidInput).await;
    }
    let create = tool(
        run_id,
        r#"{"tool":"create_issue","title":"수정","body":""}"#,
    );
    let mut forged = create.clone();
    if let Client::Tool { secret, .. } = &mut forged {
        *secret = Secret([0; 32]);
    }
    denied(&mut socket, forged, Code::Unauthorized).await;

    let result = request(&mut socket, create.clone()).await;
    let Server::ToolReply { json } = &result else {
        panic!("expected a tool result");
    };
    let receipt: Receipt = serde_json::from_str(json).unwrap();
    assert_eq!(receipt.department_id, department_id.to_string());
    assert!(receipt.issue_id.is_some());
    assert!(request(&mut socket, create.clone()).await == result);

    let approval_id = Uuid::new_v4();
    let expired = Client::Event {
        run_id,
        seq: 2,
        event: RuntimeEvent::RequestPending {
            approval_id,
            native_id: "approval".into(),
            kind: "file".into(),
            summary: "Write".into(),
            expires_at: 1,
        },
    };
    assert!(request(&mut socket, expired).await == ack(run_id, 2));
    denied(&mut socket, create.clone(), Code::Unauthorized).await;
    assert!(
        request(&mut socket, poll()).await
            == Server::Work {
                job: Job::Respond {
                    run_id,
                    approval_id,
                    allow: false
                }
            }
    );
    let response = Client::ResponseAck {
        run_id,
        approval_id,
        allowed: false,
    };
    assert!(request(&mut socket, response).await == Server::Ack {});
    assert!(request(&mut socket, create.clone()).await == result);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM issue")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);

    let followup = act(
        &app,
        &machine,
        HumanAction::Chat {
            department_id,
            body: "Then".into(),
        },
    )
    .await;
    let steer = Client::Poll {
        can_start: false,
        can_steer: vec![run_id],
    };
    let Server::Work {
        job: Job::Input { message_id, .. },
    } = request(&mut socket, steer).await
    else {
        panic!("expected steering");
    };
    assert_eq!(followup.message_id.unwrap(), message_id.to_string());
    assert!(request(&mut socket, Client::InputAck { run_id, message_id }).await == Server::Ack {});

    act(
        &app,
        &machine,
        HumanAction::StopRun {
            target_run_id: run_id,
        },
    )
    .await;
    let Server::Work {
        job: Job::Stop { command_id, .. },
    } = request(&mut socket, poll()).await
    else {
        panic!("expected stop");
    };
    assert!(request(&mut socket, Client::StopAck { command_id, run_id }).await == Server::Ack {});
    let terminal = Client::Event {
        run_id,
        seq: 3,
        event: RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            native_stop_reason: None,
            result: "Stopped".into(),
        },
    };
    assert!(request(&mut socket, terminal).await == ack(run_id, 3));
    denied(&mut socket, create, Code::Unauthorized).await;
    assert!(request(&mut socket, poll()).await == Server::Work { job: Job::Idle {} });
}

#[tokio::test]
async fn even_known_run_secrets_cannot_cross_workspaces_or_override_a_replacement() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let other = app.pair("BBBB-CCCC").await;
    let mut old = app.ready(&machine).await;
    let mut foreign = app.ready(&other).await;
    let (_, run_id) = start(&app, &machine, &mut old).await;
    let call = tool(run_id, r#"{"tool":"list_issues"}"#);
    denied(&mut foreign, call.clone(), Code::Unauthorized).await;
    denied(&mut foreign, started(run_id), Code::NotFound).await;
    denied(&mut foreign, Client::Lost { run_id }, Code::NotFound).await;
    let local = LocalCursor {
        run_id,
        through: 1,
        acked: 0,
        active: true,
    };
    denied(
        &mut foreign,
        Client::Sync {
            local: vec![local],
            after: None,
        },
        Code::NotFound,
    )
    .await;

    assert!(request(&mut old, started(run_id)).await == ack(run_id, 1));
    let mut current = app.ready(&machine).await;
    denied(&mut old, call.clone(), Code::Revoked).await;
    closed(&mut old).await;
    assert!(matches!(
        request(&mut current, call).await,
        Server::ToolReply { .. }
    ));
    assert!(request(&mut current, started(run_id)).await == ack(run_id, 1));

    let mut latest = app.ready(&machine).await;
    denied(&mut current, started(run_id), Code::Revoked).await;
    closed(&mut current).await;
    assert!(request(&mut latest, started(run_id)).await == ack(run_id, 1));
    let conflict = Client::Event {
        run_id,
        seq: 1,
        event: RuntimeEvent::TextDelta {
            text: "forged".into(),
        },
    };
    denied(&mut latest, conflict, Code::IdempotencyConflict).await;
}

#[tokio::test]
async fn lost_can_interleave_with_server_pages_and_extra_local_batches_never_restart_paging() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut socket = app.ready(&machine).await;
    let department_id = department(&app, &machine, &mut socket).await;
    for n in 0..=PAGE_SIZE {
        let receipt = act(
            &app,
            &machine,
            HumanAction::CreateIssue {
                department_id,
                title: format!("Issue {n}"),
                body: String::new(),
                origin_message_id: None,
            },
        )
        .await;
        let issue_id = receipt.issue_id.unwrap().parse().unwrap();
        act(
            &app,
            &machine,
            HumanAction::StartIssue {
                issue_id,
                fresh: false,
            },
        )
        .await;
    }
    drop(socket);
    let mut socket = app.login(&machine).await;
    assert!(matches!(
        request(&mut socket, sync(None)).await,
        Server::Synced { next: Some(_), .. }
    ));
    denied(&mut socket, poll(), Code::InvalidInput).await;
    closed(&mut socket).await;

    let mut socket = app.login(&machine).await;
    let Server::Synced {
        runs,
        next: Some(id),
    } = request(&mut socket, sync(None)).await
    else {
        panic!("expected multiple pages");
    };
    assert_eq!(runs.len(), PAGE_SIZE);
    let run_id = runs[0].run_id;
    assert!(request(&mut socket, Client::Lost { run_id }).await == Server::Ack {});
    assert!(
        matches!(request(&mut socket, sync(Some(id))).await, Server::Synced { next: None, runs } if runs.len() == 1)
    );
    let local = LocalCursor {
        run_id,
        through: 0,
        acked: 0,
        active: true,
    };
    let extra = Client::Sync {
        local: vec![local],
        after: None,
    };
    assert!(matches!(
        request(&mut socket, extra).await,
        Server::Synced { next: Some(_), .. }
    ));
    assert!(matches!(
        request(&mut socket, poll()).await,
        Server::Work { job: Job::Start(_) }
    ));
}
