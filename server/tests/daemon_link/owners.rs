use super::{owner::Owner, *};
use akaito_protocol::{Role, RuntimeEvent};
use serde_json::{Value, json};

async fn attach(app: &Instance, owner: &Owner<'_>, repository: Uuid) -> (Socket, Uuid, Secret) {
    let issued = app
        .expect(owner.request("pairing-codes", Some(json!({}))), 201)
        .await;
    let code = issued["code"].as_str().unwrap();
    let mut pairing = app.connect().await;
    let Server::Paired {
        workspace_id,
        daemon_id,
        token,
    } = request(&mut pairing, pair(code)).await
    else {
        panic!("expected a machine credential");
    };
    assert_eq!(workspace_id, owner.workspace);
    closed(&mut pairing).await;
    let mut retry = app.connect().await;
    denied(&mut retry, pair(code), Code::Unauthorized).await;
    closed(&mut retry).await;

    let mut socket = app.connect().await;
    let welcome = Server::Welcome {
        workspace_id,
        daemon_id,
    };
    assert!(request(&mut socket, login(&token)).await == welcome);
    let synced = Server::Synced {
        runs: vec![],
        next: None,
    };
    assert!(request(&mut socket, sync(None)).await == synced);
    assert!(request(&mut socket, register(repository)).await == Server::Ack {});
    let page = owner.get("machines").await;
    let machines = page["items"].as_array().unwrap();
    assert_eq!(machines.len(), 1);
    assert_eq!(machines[0]["id"], json!(daemon_id));
    assert_eq!(machines[0]["status"], "online");
    let repos = owner
        .get(&format!("machines/{daemon_id}/repositories"))
        .await;
    assert!(repos["items"] == json!([{"id":repository,"name":"project","default_branch":"main"}]));
    assert!(machines[0]["repositories"] == repos["items"]);
    (socket, daemon_id, token)
}

async fn event(socket: &mut Socket, run_id: Uuid, seq: i64, event: RuntimeEvent) {
    let ack = request(socket, Client::Event { run_id, seq, event }).await;
    assert!(
        ack == Server::EventAck {
            run_id,
            cursor: seq,
            turn_continues: false
        }
    );
}

fn pending(approval_id: Uuid) -> RuntimeEvent {
    RuntimeEvent::RequestPending {
        approval_id,
        native_id: format!("private-{approval_id}"),
        kind: "file".into(),
        summary: "수정".into(),
        expires_at: i64::MAX,
    }
}

#[tokio::test]
async fn only_the_owner_can_decide_and_revocation_fences_even_a_concurrent_grant() {
    let app = Instance::start().await;
    let a = Owner::new(&app, "mina").await;
    let b = Owner::new(&app, "jun").await;
    // Try both B's own workspace with A's object IDs and A's workspace with B's session.
    let mut outsider = b.clone();
    outsider.workspace = a.workspace;
    app.not_found(outsider.request("pairing-codes", Some(json!({}))))
        .await;
    app.not_found(outsider.request("machines", None)).await;
    let repository = Uuid::new_v4();
    let (mut socket, machine, token) = attach(&app, &a, repository).await;
    let (mut other, _, _) = attach(&app, &b, Uuid::new_v4()).await;
    let revoke = format!("machines/{machine}/revoke");
    let create = json!({"action":"create_department", "settings":{
        "name":"개발", "repository_id":repository, "runtime":"fake"
    }});
    for actor in [&b, &outsider] {
        for req in [
            actor.request(&format!("machines/{machine}/repositories"), None),
            actor.request(&revoke, Some(json!({}))),
            actor.action(Uuid::new_v4(), &create),
        ] {
            app.not_found(req).await;
        }
    }

    let created = app.expect(a.action(Uuid::new_v4(), &create), 200).await;
    let dept = created["department_id"].as_str().unwrap();
    let home = format!("departments/{dept}");
    let chat = json!({"action":"chat", "department_id":dept, "body":"Review"});
    let key = Uuid::new_v4();
    let receipt = app.expect(a.action(key, &chat), 200).await;
    let queued = a.get(&home).await;
    let attempt = &queued["thread"]["attempts"]["items"][0];
    assert_eq!(attempt["status"], "queued");
    assert_eq!(attempt["initiated_by"]["id"], json!(a.actor));
    assert!(request(&mut other, poll()).await == Server::Work { job: Job::Idle {} });
    let Server::Work {
        job: Job::Start(job),
    } = request(&mut socket, poll()).await
    else {
        panic!("expected queued home work");
    };
    let run_id = job.run_id;
    assert_eq!(receipt["run_id"], json!(run_id));
    assert_eq!(receipt["message_id"], json!(job.origin_message_id));
    assert_eq!(created["department_id"], json!(job.department_id));
    assert_eq!(attempt["id"], json!(run_id));
    assert_eq!(attempt["actor"]["id"], json!(job.actor_id));
    assert!(job.role == Role::Coordinator && job.repository_id == repository);
    let secret = Secret([7; 32]);
    let start = Client::StartAck {
        run_id,
        command_id: job.command_id,
        secret: secret.clone(),
    };
    let launch = Server::Launch {
        run_id,
        launch: true,
    };
    assert!(request(&mut socket, start).await == launch);
    let tool = Client::Tool {
        run_id,
        secret,
        request_id: Uuid::new_v4(),
        payload: r#"{"tool":"list_issues"}"#.into(),
    };
    denied(&mut other, tool.clone(), Code::Unauthorized).await;
    assert!(matches!(
        request(&mut socket, tool).await,
        Server::ToolReply { .. }
    ));
    event(
        &mut socket,
        run_id,
        1,
        RuntimeEvent::TurnStarted {
            native_ref: Some("private session".into()),
            history_lost: false,
            can_steer: true,
            checkout: None,
        },
    )
    .await;

    let first = Uuid::new_v4();
    event(&mut socket, run_id, 2, pending(first)).await;
    let events = format!("runs/{run_id}/events");
    let history = format!("approvals?run_id={run_id}");
    let decision = |id| format!("approvals/{id}/decision");
    let allow =
        |actor: &Owner, id| actor.request(&decision(id), Some(json!({"decision":"allow_once"})));
    let response = |approval_id, allowed| Client::ResponseAck {
        run_id,
        approval_id,
        allowed,
    };
    denied(&mut other, response(first, true), Code::NotFound).await;
    denied(&mut socket, response(first, true), Code::InvalidInput).await;
    for actor in [&b, &outsider] {
        for req in [
            actor.request(&events, None),
            actor.request(&history, None),
            allow(actor, first),
        ] {
            app.not_found(req).await;
        }
    }
    let forged = json!({"decision":"allow_once","decided_by":b.actor});
    assert!(
        app.expect(a.request(&decision(first), Some(forged)), 422)
            .await
            == json!({"code":"invalid_input"})
    );
    assert!(b.get("approvals").await["items"] == json!([]));
    let inbox = a.get("approvals").await;
    assert_eq!(inbox["items"][0]["id"], json!(first));
    assert_eq!(inbox["items"][0]["actor_id"], json!(job.actor_id));
    let grant = app.expect(allow(&a, first), 200).await;
    assert_eq!(grant["id"], json!(first));
    assert_eq!(grant["decision"], "allow_once");
    assert_eq!(grant["decided_by"], json!(a.actor));
    assert!(grant["allowed"].is_null());
    let job = Job::Respond {
        run_id,
        approval_id: first,
        allow: true,
    };
    assert!(request(&mut other, poll()).await == Server::Work { job: Job::Idle {} });
    assert!(request(&mut socket, poll()).await == Server::Work { job });
    assert!(request(&mut socket, response(first, true)).await == Server::Ack {});
    let saved = app.expect(allow(&a, first), 200).await;
    assert_eq!(saved["id"], json!(first));
    assert_eq!(saved["allowed"], true);
    assert!(saved["responded_at"].is_i64());

    let second = Uuid::new_v4();
    event(&mut socket, run_id, 3, pending(second)).await;
    let progress = a.get(&events).await;
    assert_eq!(progress["next_after"], 3);
    assert!(
        progress["items"][2]["event"]
            == json!({
                "type":"request_pending","approval_id":second,"kind":"file","summary":"수정","expires_at":i64::MAX
            })
    );
    assert!(!progress.to_string().contains("private"));
    assert_eq!(a.get("approvals").await["items"][0]["id"], json!(second));

    let grant = || allow(&a, second);
    let revoke = || a.request(&revoke, Some(json!({})));
    let ((status, _, result), revoked) = tokio::join!(app.send(grant()), app.expect(revoke(), 200));
    // A denial is a valid receipt for either decision. Revocation must prevent the write.
    denied(&mut socket, response(second, false), Code::Revoked).await;
    closed(&mut socket).await;
    let mut retry = app.connect().await;
    denied(&mut retry, login(&token), Code::Unauthorized).await;
    closed(&mut retry).await;
    assert_eq!(revoked["id"], json!(machine));
    assert!(revoked["revoked_at"].is_i64());
    assert!(app.expect(revoke(), 200).await == revoked);
    assert!(app.expect(grant(), status).await == result);
    assert!(a.get("approvals").await["items"] == json!([]));
    let records = a.get(&history).await;
    let rows = records["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&saved));
    let raced = rows.iter().find(|row| row["id"] == json!(second)).unwrap();
    for field in ["responded_at", "allowed"] {
        assert!(raced.get(field).is_some_and(Value::is_null), "{field}");
    }
    match status {
        200 => {
            assert!(raced == &result);
            assert_eq!(raced["decision"], "allow_once");
            assert_eq!(raced["decided_by"], json!(a.actor));
        }
        409 => {
            assert!(result == json!({"code":"idempotency_conflict"}));
            assert_eq!(raced["decision"], "canceled");
            assert!(raced["decided_by"].is_null());
            assert_eq!(raced["decided_at"], revoked["revoked_at"]);
        }
        _ => panic!("unexpected decision status {status}"),
    }

    assert!(app.expect(a.action(key, &chat), 200).await == receipt);
    app.not_found(a.action(Uuid::new_v4(), &chat)).await;
    assert!(a.get(&events).await == progress);
    assert_eq!(a.get("machines").await["items"][0]["status"], "revoked");
    assert!(request(&mut other, poll()).await == Server::Work { job: Job::Idle {} });
    let detail = a.get(&home).await;
    let thread = &detail["thread"];
    assert_eq!(thread["messages"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(thread["messages"]["items"][0]["id"], receipt["message_id"]);
    let attempts = thread["attempts"]["items"].as_array().unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0]["id"], json!(run_id));
    assert_eq!(attempts[0]["status"], "unknown");
    assert!(attempts[0]["ended_at"].is_null());
    let activity = thread["activity"]["items"].as_array().unwrap();
    let revoked = activity
        .iter()
        .find(|row| row["action"] == "machine_revoked")
        .unwrap();
    assert_eq!(revoked["actor"]["id"], json!(a.actor));
    assert_eq!(revoked["initiated_by"]["id"], json!(a.actor));
    assert_eq!(revoked["before"], "waiting_approval");
    assert_eq!(revoked["after"], json!(run_id));
}
