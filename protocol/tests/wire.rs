use akaito_protocol::*;
use serde_json::{Value, json};
use uuid::Uuid;

const RUN: Uuid = Uuid::from_u128(1);
const CMD: Uuid = Uuid::from_u128(2);
const SECRET: Secret = Secret([77; 32]);

fn client(request: Client) {
    let raw = request.encode().unwrap();
    assert!(Client::decode(&raw).unwrap() == request);
    assert!(Server::decode(&raw).is_err());
}

fn server(reply: Server) {
    let raw = reply.encode().unwrap();
    assert!(Server::decode(&raw).unwrap() == reply);
    assert!(Client::decode(&raw).is_err());
}

fn event(event: RuntimeEvent) -> Client {
    Client::Event {
        run_id: RUN,
        seq: 1,
        event,
    }
}

fn work(job: Job) -> Server {
    Server::Work { job }
}

fn start() -> Start {
    Start {
        command_id: CMD,
        run_id: RUN,
        repository_id: Uuid::from_u128(3),
        session_id: Uuid::from_u128(4),
        department_id: Uuid::from_u128(5),
        department_name: "개발".into(),
        actor_id: Uuid::from_u128(6),
        actor_name: "솔".into(),
        runtime: Runtime::OpenCode,
        role: Role::Worker,
        issue: Some(IssueContext {
            id: Uuid::from_u128(7),
            worktree_id: Uuid::from_u128(8),
            number: 4,
            title: "잠금 수정".into(),
            body: String::new(),
        }),
        origin_message_id: Some(Uuid::from_u128(9)),
        prompt: "시작".into(),
        recent: vec![RecentMessage {
            role: ActorKind::Human,
            name: "미나".into(),
            text: "Start the tests".into(),
        }],
        last_result: Some("First pass".into()),
    }
}

#[test]
fn round_trip_link_messages_in_only_their_direction() {
    client(Client::Pair {
        code: "7KQ4-MX2P".into(),
        name: "노트북".into(),
    });
    client(Client::Login {
        token: SECRET,
        runtimes: vec![Runtime::Fake, Runtime::Codex, Runtime::OpenCode],
    });
    client(Client::Register {
        repository_id: CMD,
        name: "demo".into(),
        default_branch: Some("main".into()),
    });
    client(Client::Sync {
        local: vec![LocalCursor {
            run_id: RUN,
            through: 2,
            acked: 1,
            active: true,
        }],
        after: Some(CMD),
    });
    client(Client::Lost { run_id: RUN });
    client(Client::Poll {
        can_start: false,
        can_steer: vec![RUN],
    });
    client(Client::StartAck {
        command_id: CMD,
        run_id: RUN,
        secret: SECRET,
    });
    client(Client::StopAck {
        command_id: CMD,
        run_id: RUN,
    });
    client(Client::InputAck {
        run_id: RUN,
        message_id: CMD,
    });
    client(Client::ResponseAck {
        run_id: RUN,
        approval_id: CMD,
        allowed: false,
    });
    server(Server::Paired {
        workspace_id: CMD,
        daemon_id: RUN,
        token: SECRET,
    });
    server(Server::Welcome {
        workspace_id: CMD,
        daemon_id: RUN,
    });
    server(Server::Ack {});
    server(Server::Synced {
        runs: vec![RemoteCursor {
            run_id: RUN,
            status: RunStatus::Running,
            cursor: 1,
            turn_continues: false,
        }],
        next: Some(CMD),
    });
    server(Server::Launch {
        run_id: RUN,
        launch: false,
    });
    server(Server::ToolReply {
        json: r#"{"items":[]}"#.into(),
    });
    server(Server::EventAck {
        run_id: RUN,
        cursor: 0,
        turn_continues: false,
    });
    server(Server::Error {
        code: ErrorCode::Revoked,
    });
}

#[test]
fn round_trip_jobs_and_check_flat_start_schema() {
    let worker = work(Job::Start(Box::new(start())));
    let frame: Value = serde_json::from_str(&worker.encode().unwrap()).unwrap();
    assert_eq!(frame["v"], 2);
    assert_eq!(frame["message"]["type"], "work");
    let job = &frame["message"]["job"];
    assert_eq!(job["type"], "start");
    assert_eq!(job["runtime"], "opencode");
    assert_eq!(job["command_id"], CMD.to_string());
    assert_eq!(job["issue"]["number"], 4);
    server(worker);
    let home = Start {
        role: Role::Coordinator,
        issue: None,
        last_result: None,
        ..start()
    };
    server(work(Job::Start(Box::new(home))));
    server(work(Job::Idle {}));
    server(work(Job::Stop {
        command_id: CMD,
        run_id: RUN,
    }));
    for mode in [InputMode::Prompt, InputMode::Steer] {
        server(work(Job::Input {
            run_id: RUN,
            message_id: CMD,
            mode,
            body: "테스트\n다시".into(),
            notices: vec![],
        }));
    }
    server(work(Job::Respond {
        run_id: RUN,
        approval_id: CMD,
        allow: false,
    }));
}

#[test]
fn round_trip_all_runtime_events() {
    use RuntimeEvent::*;
    for e in [
        TurnStarted {
            native_ref: Some("session".into()),
            history_lost: true,
            can_steer: false,
            checkout: Some(Checkout {
                base_revision: "a".repeat(40),
                branch: "akaito/4".into(),
            }),
        },
        TextDelta {
            text: "테스트".into(),
        },
        ToolStarted {
            native_id: "call-1".into(),
            name: "read_issue".into(),
            summary: "reading".into(),
        },
        ToolUpdated {
            native_id: "call-1".into(),
            summary: "progress".into(),
        },
        ToolFinished {
            native_id: "call-1".into(),
            summary: "done".into(),
        },
        RequestPending {
            approval_id: CMD,
            native_id: "request".into(),
            kind: "command".into(),
            summary: "Review".into(),
            expires_at: 1_800_000_000_000,
        },
        RequestWithdrawn { approval_id: CMD },
        Usage {
            input_tokens: 18,
            output_tokens: 53,
        },
        TurnFinished {
            outcome: Outcome::Canceled,
            native_stop_reason: Some("stop".into()),
            result: String::new(),
        },
        RuntimeDisconnected {
            reason: "lost".into(),
            proven_stopped: false,
        },
    ] {
        client(event(e));
    }
}

#[test]
fn tool_payload_remains_verbatim_including_duplicate_fields() {
    let payload = r#" { "tool":"comment", "body":"x", "body":"y" } "#.to_owned();
    let request = Client::Tool {
        run_id: RUN,
        secret: SECRET,
        request_id: CMD,
        payload: payload.clone(),
    };
    let frame = request.encode().unwrap();
    client(request);
    let Client::Tool { payload: saved, .. } = Client::decode(&frame).unwrap() else {
        panic!("tool request changed type")
    };
    assert_eq!(saved, payload);
}

#[test]
fn reject_bad_envelopes_unknown_and_duplicate_fields() {
    for raw in [
        r#"[1,{"type":"ack"}]"#,
        r#"{"message":{"type":"ack"}}"#,
        r#"{"v":2,"v":2,"message":{"type":"ack"}}"#,
        r#"{"v":2,"message":{"type":"ack"},"message":{"type":"ack"}}"#,
        r#"{"v":2,"message":{"type":"ack"},"extra":true}"#,
        r#"{"v":2,"message":["ack"]}"#,
        r#"{"v":2,"message":{"type":2}}"#,
        r#"{"v":2,"message":{"type":"work","job":{"type":0}}}"#,
        r#"{"v":2,"message":{"type":"ack","type":"ack"}}"#,
        r#"{"v":2,"message":{"type":"ack","actor_id":null}}"#,
        r#"{"v":2,"message":{"type":"work","job":{"type":"idle","command":"x"}}}"#,
        r#"{"v":2,"message":{"type":"error","code":{"unauthorized":null}}}"#,
        r#"{"v":2,"message":{"type":"error","code":"details"}}"#,
        r#"{"v":2,"message":{"type":"ack"}}{}"#,
    ] {
        assert_eq!(
            Server::decode(raw).err(),
            Some(WireError::InvalidInput),
            "{raw}"
        );
    }
    for raw in [
        r#"{"v":2,"message":["pair","x","y"]}"#,
        r#"{"v":2,"message":{"type":"login","token":[1,2,3],"runtimes":[]}}"#,
        r#"{"v":2,"message":{"type":"pair","code":"x","name":"y","name":"z"}}"#,
        r#"{"v":2,"message":{"type":"pair","code":"x","name":"y","actor_id":"x"}}"#,
        r#"{"v":2,"message":{"type":"sync","local":[],"after":null,"after":null}}"#,
    ] {
        assert_eq!(
            Client::decode(raw).err(),
            Some(WireError::InvalidInput),
            "{raw}"
        );
    }
    let future = r#"{"v":1,"message":{"type":"future"}}"#;
    assert_eq!(
        Client::decode(future).err(),
        Some(WireError::UnsupportedVersion)
    );
    assert_eq!(
        Server::decode(future).err(),
        Some(WireError::UnsupportedVersion)
    );
}

#[test]
fn reject_nested_positional_records_and_remote_control_fields() {
    let frame = work(Job::Start(Box::new(start()))).encode().unwrap();
    let valid: Value = serde_json::from_str(&frame).unwrap();
    for field in [
        "path",
        "executable",
        "native_ref",
        "shell",
        "command",
        "branch",
    ] {
        let mut forged = valid.clone();
        forged["message"]["job"][field] = json!("untrusted");
        assert!(Server::decode(&forged.to_string()).is_err(), "{field}");
    }
    for (field, bad) in [
        ("issue", json!([CMD, RUN, 4, "잠금 수정", ""])),
        ("recent", json!([["human", "미나", "Start the tests"]])),
        ("runtime", json!({"fake": null})),
        ("role", json!("coordinator")),
        ("session_id", json!("../../somewhere")),
    ] {
        let mut forged = valid.clone();
        forged["message"]["job"][field] = bad;
        assert!(Server::decode(&forged.to_string()).is_err(), "{field}");
    }
    let duplicate = frame.replace(r#""title":"#, r#""title":"other","title":"#);
    assert_ne!(duplicate, frame);
    assert!(Server::decode(&duplicate).is_err());
    let cursor = json!({"v":2,"message":{"type":"sync","local":[[RUN,2,1,true]]}});
    assert!(Client::decode(&cursor.to_string()).is_err());
    let event = json!({"v":2,"message":{
        "type":"event","seq":1,"run_id":RUN,
        "event":{"type":"turn_started","history_lost":false,"can_steer":true,"checkout":["abc","main"]}
    }});
    assert!(Client::decode(&event.to_string()).is_err());
    let numeric_tag = json!({"v":2, "message": {
        "type":"event", "seq":1, "run_id":RUN, "event":{"type":1, "text":"delta"}
    }});
    assert!(Client::decode(&numeric_tag.to_string()).is_err());
}

#[test]
fn exact_secrets_and_bounded_distinct_runtime_lists() {
    for token in [
        json!(vec![0; 31]),
        json!(vec![0; 33]),
        json!(vec![256; 32]),
        json!("token"),
    ] {
        let value = json!({"v":2,"message":{"type":"login","token":token,"runtimes":["fake"]}});
        assert!(Client::decode(&value.to_string()).is_err());
    }
    for runtimes in [
        json!(["fake", "fake"]),
        json!([{"codex":null}]),
        json!(["shell"]),
    ] {
        let value = json!({"v":2,"message":{"type":"login","token":SECRET,"runtimes":runtimes}});
        assert!(Client::decode(&value.to_string()).is_err());
    }
    let bad = r#"{"v":2,"message":{"type":"pair","code":"sensitive","name":""}}"#;
    let error = Client::decode(bad).err().unwrap();
    assert_eq!(error.to_string(), "invalid_input");
    assert_eq!(ErrorCode::from(error), ErrorCode::InvalidInput);
}

#[test]
fn cursors_and_sequences_are_bounded_and_consistent() {
    let mut local: Vec<_> = (0..PAGE_SIZE)
        .map(|index| LocalCursor {
            run_id: Uuid::from_u128(index as u128),
            through: 1,
            acked: 0,
            active: true,
        })
        .collect();
    client(Client::Sync {
        local: local.clone(),
        after: None,
    });
    local[0].acked = 2;
    assert!(
        Client::Sync {
            local: local.clone(),
            after: None
        }
        .encode()
        .is_err()
    );
    local.push(local[1].clone());
    assert_eq!(
        Client::Sync { local, after: None }.encode().err(),
        Some(WireError::TooLarge)
    );
    let mut runs: Vec<_> = (0..PAGE_SIZE * 2)
        .map(|index| RemoteCursor {
            run_id: Uuid::from_u128(index as u128),
            cursor: 0,
            status: RunStatus::Unknown,
            turn_continues: false,
        })
        .collect();
    server(Server::Synced {
        runs: runs.clone(),
        next: None,
    });
    runs[0].run_id = RUN;
    assert!(
        Server::Synced {
            runs: runs.clone(),
            next: None
        }
        .encode()
        .is_err()
    );
    runs.push(runs[1].clone());
    assert_eq!(
        Server::Synced { runs, next: None }.encode().err(),
        Some(WireError::TooLarge)
    );
    let usage = RuntimeEvent::Usage {
        input_tokens: 2,
        output_tokens: 3,
    };
    for seq in [-1, 0] {
        let bad = Client::Event {
            run_id: RUN,
            seq,
            event: usage.clone(),
        };
        assert!(bad.encode().is_err());
        assert!(Client::decode(&json!({"v":2,"message":bad}).to_string()).is_err());
    }
    assert!(
        event(RuntimeEvent::Usage {
            input_tokens: -1,
            output_tokens: 1
        })
        .encode()
        .is_err()
    );
    assert!(
        Server::EventAck {
            run_id: RUN,
            cursor: -1,
            turn_continues: false
        }
        .encode()
        .is_err()
    );
}

#[test]
fn text_limits_count_scalars_and_reject_excess_in_both_directions() {
    let delta = |len| {
        event(RuntimeEvent::TextDelta {
            text: "🐿".repeat(len),
        })
    };
    client(delta(MAX_TEXT_CHARS));
    let bad = delta(MAX_TEXT_CHARS + 1);
    assert_eq!(bad.encode().err(), Some(WireError::TooLarge));
    assert_eq!(
        Client::decode(&json!({"v":2,"message":bad}).to_string()).err(),
        Some(WireError::TooLarge)
    );
    let mut job = start();
    job.recent = vec![job.recent[0].clone(); MAX_RECENT];
    server(work(Job::Start(Box::new(job.clone()))));
    job.recent.push(job.recent[0].clone());
    let too_much = work(Job::Start(Box::new(job)));
    assert_eq!(too_much.encode().err(), Some(WireError::TooLarge));
    assert_eq!(
        Server::decode(&json!({"v":2,"message":too_much}).to_string()).err(),
        Some(WireError::TooLarge)
    );
    assert!(
        Client::Pair {
            code: "x".into(),
            name: "machine\n".into()
        }
        .encode()
        .is_err()
    );
}

#[test]
fn tool_json_and_escaped_frame_bytes_are_independently_bounded() {
    for payload in ["", "[]", "{", "{}{}"] {
        assert!(
            Server::ToolReply {
                json: payload.into()
            }
            .encode()
            .is_err()
        );
    }
    let tool = |len| Client::Tool {
        run_id: RUN,
        request_id: CMD,
        secret: SECRET,
        payload: format!("{{}}{}", " ".repeat(len - 2)),
    };
    client(tool(MAX_TOOL_BYTES));
    assert_eq!(
        tool(MAX_TOOL_BYTES + 1).encode().err(),
        Some(WireError::TooLarge)
    );
    let huge = Server::ToolReply {
        json: format!("{{}}{}", " ".repeat(MAX_TOOL_REPLY_BYTES)),
    };
    assert_eq!(huge.encode().err(), Some(WireError::TooLarge));
    // Whitespace is valid after a JSON object. Each LF needs two wire bytes.
    let escaped = Server::ToolReply {
        json: format!("{{}}{}", "\n".repeat(MAX_FRAME_BYTES / 2)),
    };
    assert!(escaped.validate().is_ok());
    assert_eq!(escaped.encode().err(), Some(WireError::TooLarge));
    let valid = Server::Ack {}.encode().unwrap();
    let mut exact = valid;
    exact.push_str(&" ".repeat(MAX_FRAME_BYTES - exact.len()));
    assert_eq!(exact.len(), MAX_FRAME_BYTES);
    assert!(Server::decode(&exact).is_ok());
    exact.push(' ');
    assert_eq!(Client::decode(&exact).err(), Some(WireError::TooLarge));
    assert_eq!(Server::decode(&exact).err(), Some(WireError::TooLarge));
}

#[test]
fn terminal_text_preserves_clipping_evidence_through_journal_and_replay() {
    let prefix = " ".repeat(MAX_TEXT_CHARS - 7) + "@Tansy";
    let reason = terminal_text(&"종료".repeat(9_000));
    assert_eq!(reason, format!("{}종", "종료".repeat(8_192)));
    for (suffix, expected) in [("…", "…"), (".domain", ".d")] {
        let result = terminal_text(&format!("{prefix}{suffix}"));
        assert_eq!(result, format!("{prefix}{expected}"));
        assert_eq!(terminal_text(&result), result);
        let finished = RuntimeEvent::TurnFinished {
            outcome: Outcome::Succeeded,
            native_stop_reason: Some(reason.clone()),
            result,
        };
        let journal = serde_json::to_string(&finished).unwrap();
        let replay = event(serde_json::from_str(&journal).unwrap());
        assert_eq!(event(finished).encode().unwrap(), replay.encode().unwrap());
        client(replay);
    }

    let raw = format!("\t\0\n\r\u{0085}{}", "🦉".repeat(20_000));
    let clean = terminal_text(&raw);
    assert_eq!(
        clean,
        format!("\t�\n\r�{}", "🦉".repeat(MAX_TEXT_CHARS - 4))
    );
    client(event(RuntimeEvent::RuntimeDisconnected {
        reason: clean,
        proven_stopped: true,
    }));
}

#[test]
fn terminal_fields_reject_unprepared_controls_and_excess() {
    use RuntimeEvent::{RuntimeDisconnected, TurnFinished};
    for (value, expected) in [
        ("raw\0".to_owned(), WireError::InvalidInput),
        ("가".repeat(MAX_TEXT_CHARS + 2), WireError::TooLarge),
    ] {
        for bad in [
            TurnFinished {
                outcome: Outcome::Failed,
                result: value.clone(),
                native_stop_reason: None,
            },
            TurnFinished {
                outcome: Outcome::Failed,
                result: String::new(),
                native_stop_reason: Some(value.clone()),
            },
            RuntimeDisconnected {
                reason: value,
                proven_stopped: false,
            },
        ] {
            let request = event(bad);
            assert_eq!(request.encode().err(), Some(expected));
            let frame = json!({"v":2, "message":request}).to_string();
            assert_eq!(Client::decode(&frame).err(), Some(expected));
        }
    }
    let job = Start {
        last_result: Some("a".repeat(MAX_TEXT_CHARS + 1)),
        ..start()
    };
    assert_eq!(job.validate().err(), Some(WireError::TooLarge));
}

#[test]
fn zero_cursors_cannot_continue_turns_and_issue_titles_are_single_lines() {
    let reject = |reply: Server| {
        assert_eq!(reply.encode().err(), Some(WireError::InvalidInput));
        let raw = json!({"v":2, "message":reply}).to_string();
        assert_eq!(Server::decode(&raw).err(), Some(WireError::InvalidInput));
    };
    for cursor in [0, 1] {
        let ack = Server::EventAck {
            run_id: RUN,
            cursor,
            turn_continues: true,
        };
        let sync = Server::Synced {
            runs: vec![RemoteCursor {
                run_id: RUN,
                status: RunStatus::Running,
                cursor,
                turn_continues: true,
            }],
            next: None,
        };
        for reply in [ack, sync] {
            if cursor == 0 {
                reject(reply);
            } else {
                server(reply);
            }
        }
    }
    for separator in ['\u{2028}', '\u{2029}'] {
        let mut job = start();
        job.issue.as_mut().unwrap().title.push(separator);
        reject(work(Job::Start(Box::new(job))));
    }
}

#[test]
fn input_notices_are_bounded_system_objects_on_prompts_only() {
    let input = |mode, notices| {
        work(Job::Input {
            run_id: RUN,
            message_id: CMD,
            mode,
            body: "다음".into(),
            notices,
        })
    };
    let empty = input(InputMode::Prompt, Vec::new());
    let raw = empty.encode().unwrap();
    assert!(!raw.contains("notices"));
    assert!(Server::decode(&raw).unwrap() == empty);

    let notice = RecentMessage {
        role: ActorKind::System,
        name: "가".repeat(MAX_NAME_CHARS),
        text: "🦉".repeat(MAX_TEXT_CHARS),
    };
    server(input(InputMode::Prompt, vec![notice.clone(); MAX_RECENT]));
    let reject = |job: Server, error| {
        assert_eq!(job.encode().err(), Some(error));
        let raw = json!({"v": 2, "message": job}).to_string();
        assert_eq!(Server::decode(&raw).err(), Some(error));
    };
    reject(
        input(InputMode::Steer, vec![notice.clone()]),
        WireError::InvalidInput,
    );
    for role in [ActorKind::Human, ActorKind::Worker, ActorKind::Coordinator] {
        reject(
            input(
                InputMode::Prompt,
                vec![RecentMessage {
                    role,
                    ..notice.clone()
                }],
            ),
            WireError::InvalidInput,
        );
    }
    for invalid in [
        vec![notice.clone(); MAX_RECENT + 1],
        vec![RecentMessage {
            name: "n".repeat(MAX_NAME_CHARS + 1),
            ..notice.clone()
        }],
        vec![RecentMessage {
            text: "a".repeat(MAX_TEXT_CHARS + 1),
            ..notice.clone()
        }],
    ] {
        reject(input(InputMode::Prompt, invalid), WireError::TooLarge);
    }
    for value in [
        json!(null),
        json!([["system", "Akaito", "done"]]),
        json!([{"role":"system","name":"Akaito","text":"done","native_id":"x"}]),
        json!([{"role":"system","name":"\n","text":"done"}]),
    ] {
        let mut body: Value = serde_json::from_str(&raw).unwrap();
        body["message"]["job"]["notices"] = value;
        assert_eq!(
            Server::decode(&body.to_string()).err(),
            Some(WireError::InvalidInput)
        );
    }
    let raw = input(InputMode::Prompt, vec![notice]).encode().unwrap();
    let duplicate = raw.replace(r#""role":"#, r#""role":"system","role":"#);
    assert_eq!(
        Server::decode(&duplicate).err(),
        Some(WireError::InvalidInput)
    );
}
