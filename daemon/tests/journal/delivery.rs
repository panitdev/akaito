use super::*;

fn ask(approval_id: Uuid, native_id: &str, expires_at: i64) -> RuntimeEvent {
    RuntimeEvent::RequestPending {
        approval_id,
        native_id: native_id.into(),
        kind: "file".into(),
        summary: "Edit?".into(),
        expires_at,
    }
}

fn reply(run_id: Uuid, approval_id: Uuid, allow: bool) -> Job {
    Job::Respond {
        run_id,
        approval_id,
        allow,
    }
}

#[tokio::test]
async fn declined_steer_can_be_delivered_as_a_prompt_once_then_ack_precedes_finish() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let message_id = Uuid::new_v4();
    let message = |mode, body: &str| Job::Input {
        run_id: id,
        message_id,
        mode,
        body: body.into(),
        notices: vec![],
    };
    let steer = message(InputMode::Steer, "다음");
    let prompt = message(InputMode::Prompt, "다음");
    assert_eq!(input(&db, &prompt).await, Err(Error::JournalConflict));
    assert_eq!(
        input(&db, &message(InputMode::Steer, " ")).await,
        Err(Error::InvalidData)
    );
    assert_eq!(input(&db, &steer).await.unwrap(), Input::Deliver);
    // UnsupportedSteer: leave the durable input pending and stop advertising steering.
    assert_eq!(input(&db, &steer).await.unwrap(), Input::Pending);
    assert!(pending(&db, id).await.unwrap().is_none());
    let ack = Client::InputAck {
        run_id: id,
        message_id,
    };
    assert_eq!(confirmed(&db, &ack).await, Err(Error::JournalConflict));
    assert_eq!(append(&db, id, end(Outcome::Succeeded)).await.unwrap(), 1);
    assert_eq!(input(&db, &prompt).await, Err(Error::JournalConflict));
    assert_eq!(
        acknowledge(&db, id, 1, true, true).await.unwrap(),
        Ack::Continue
    );
    assert_eq!(
        acknowledge(&db, id, 1, true, true).await.unwrap(),
        Ack::Stored
    );
    assert!(get(&db, id).await.waiting_for_prompt());
    assert_eq!(
        append(
            &db,
            id,
            RuntimeEvent::TextDelta {
                text: "stray".into()
            }
        )
        .await,
        Err(Error::JournalConflict)
    );
    assert!(tool_secret(&db, id).await.is_err());
    assert_eq!(
        input(&db, &message(InputMode::Prompt, "changed")).await,
        Err(Error::JournalConflict)
    );
    assert_eq!(input(&db, &prompt).await.unwrap(), Input::Deliver);
    assert_eq!(input(&db, &prompt).await.unwrap(), Input::Pending);
    assert_eq!(input(&db, &steer).await.unwrap(), Input::Pending);
    delivered(&db, id, message_id).await.unwrap();
    assert_eq!(input(&db, &prompt).await.unwrap(), Input::Delivered);
    assert_eq!(input(&db, &steer).await.unwrap(), Input::Delivered);
    append(&db, id, ready(&db, &s).await).await.unwrap();
    assert!(tool_secret(&db, id).await.is_ok());
    append(&db, id, end(Outcome::Succeeded)).await.unwrap();
    assert!(next(&db, id).await == ack);

    db.pool().close().await;
    let db = Store::open(db.dir()).await.unwrap();
    let _lock = db.try_lock().unwrap();
    recover(&db).await.unwrap();
    assert!(next(&db, id).await == ack);
    confirmed(&db, &ack).await.unwrap();
    confirmed(&db, &ack).await.unwrap();
    assert!(matches!(next(&db, id).await, Client::Event { seq: 2, .. }));
    acknowledge(&db, id, 2, false, false).await.unwrap();
    assert!(matches!(next(&db, id).await, Client::Event { seq: 3, .. }));
    assert_eq!(
        acknowledge(&db, id, 3, false, false).await.unwrap(),
        Ack::Closed
    );
    assert_eq!(input(&db, &prompt).await.unwrap(), Input::Delivered);
    assert!(pending(&db, id).await.unwrap().is_none());
}

#[tokio::test]
async fn offline_expiry_survives_recovery_and_waits_for_the_matching_request() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    append(&db, id, ask(a, "open", i64::MAX)).await.unwrap();
    append(&db, id, ask(b, "expired", 1)).await.unwrap();
    assert_eq!(
        append(&db, id, ask(b, "new", 1)).await,
        Err(Error::JournalConflict)
    );
    assert_eq!(
        append(&db, id, ask(Uuid::new_v4(), "expired", 1)).await,
        Err(Error::JournalConflict)
    );
    assert_eq!(get(&db, id).await.through, 2);
    assert!(tool_secret(&db, id).await.is_err());
    let mut denial = due_denial(&db, id, false).await.unwrap().unwrap();
    assert!(!denial.authorize(&db).await.unwrap());
    assert_eq!(denial.native_id(), "expired");
    assert_eq!(
        responded(&db, &denial, true).await,
        Err(Error::JournalConflict)
    );
    responded(&db, &denial, false).await.unwrap();
    assert!(due_denial(&db, id, false).await.unwrap().is_none());
    let ack = Client::ResponseAck {
        run_id: id,
        approval_id: b,
        allowed: false,
    };
    assert_eq!(confirmed(&db, &ack).await, Err(Error::JournalConflict));

    db.pool().close().await;
    let db = Store::open(db.dir()).await.unwrap();
    let _lock = db.try_lock().unwrap();
    recover(&db).await.unwrap();
    assert!(matches!(next(&db, id).await, Client::Event { seq: 1, .. }));
    acknowledge(&db, id, 1, false, false).await.unwrap();
    assert!(matches!(next(&db, id).await, Client::Event { seq: 2, .. }));
    acknowledge(&db, id, 2, false, false).await.unwrap();
    assert!(next(&db, id).await == ack);
    // An early InvalidInput leaves the denial eligible for retransmission.
    for allow in [true, false] {
        assert!(matches!(
            respond(&db, &reply(id, b, allow)).await.unwrap(),
            ResponseState::Responded(false)
        ));
    }
    assert!(next(&db, id).await == ack);
    confirmed(&db, &ack).await.unwrap();
    assert!(matches!(next(&db, id).await, Client::Event { seq: 3, .. }));
    assert!(respond(&db, &reply(id, a, true)).await.is_err());
}

#[tokio::test]
async fn response_claims_are_bound_to_the_pending_run_and_persist_the_actual_outcome() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let a = Uuid::new_v4();
    let allow = reply(id, a, true);
    let deny = reply(id, a, false);
    assert!(respond(&db, &allow).await.is_err());
    append(&db, id, ask(a, "native", now_ms() + 60_000))
        .await
        .unwrap();
    assert!(respond(&db, &reply(Uuid::new_v4(), a, true)).await.is_err());
    assert_eq!(stop(&db, id, a).await, Err(Error::JournalConflict));
    assert!(!get(&db, id).await.stopping);
    let (one, two) = tokio::try_join!(respond(&db, &allow), respond(&db, &allow)).unwrap();
    let mut claim = match (one, two) {
        (ResponseState::Send(c), ResponseState::Pending)
        | (ResponseState::Pending, ResponseState::Send(c)) => c,
        _ => panic!(),
    };
    assert!(claim.authorize(&db).await.unwrap());
    assert_eq!(claim.native_id(), "native");
    assert!(respond(&db, &deny).await.is_err());
    responded(&db, &claim, false).await.unwrap();
    responded(&db, &claim, false).await.unwrap();
    assert_eq!(
        responded(&db, &claim, true).await,
        Err(Error::JournalConflict)
    );
    assert!(tool_secret(&db, id).await.is_ok());
    assert!(matches!(
        respond(&db, &allow).await.unwrap(),
        ResponseState::Responded(false)
    ));
    acknowledge(&db, id, 1, false, true).await.unwrap();
    let actual = Client::ResponseAck {
        run_id: id,
        approval_id: a,
        allowed: false,
    };
    assert!(next(&db, id).await == actual);
    assert_eq!(
        confirmed(
            &db,
            &Client::ResponseAck {
                run_id: id,
                approval_id: a,
                allowed: true
            }
        )
        .await,
        Err(Error::JournalConflict)
    );
    confirmed(&db, &actual).await.unwrap();

    let expired = Uuid::new_v4();
    append(&db, id, ask(expired, "expired", 1)).await.unwrap();
    let ResponseState::Send(mut c) = respond(&db, &reply(id, expired, true)).await.unwrap() else {
        panic!()
    };
    assert!(!c.authorize(&db).await.unwrap());
    assert!(matches!(
        respond(&db, &reply(id, expired, false)).await.unwrap(),
        ResponseState::Pending
    ));
    responded(&db, &c, false).await.unwrap();
    assert!(matches!(
        respond(&db, &reply(id, expired, false)).await.unwrap(),
        ResponseState::Responded(false)
    ));
}

#[tokio::test]
async fn stop_and_revocation_force_denial_without_reversing_an_earlier_allow() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let a = Uuid::new_v4();
    append(&db, id, ask(a, "granted", i64::MAX)).await.unwrap();
    let ResponseState::Send(mut c) = respond(&db, &reply(id, a, true)).await.unwrap() else {
        panic!()
    };
    assert!(c.authorize(&db).await.unwrap());
    responded(&db, &c, true).await.unwrap();
    let b = Uuid::new_v4();
    append(&db, id, ask(b, "lost", i64::MAX)).await.unwrap();
    let mut forced = due_denial(&db, id, true).await.unwrap().unwrap();
    assert!(!forced.authorize(&db).await.unwrap());
    responded(&db, &forced, false).await.unwrap();
    let c = Uuid::new_v4();
    append(&db, id, ask(c, "stop", i64::MAX)).await.unwrap();
    let d = Uuid::new_v4();
    append(&db, id, ask(d, "also-stop", i64::MAX))
        .await
        .unwrap();
    let stop_id = Uuid::new_v4();
    let stopping = stop(&db, id, stop_id).await.unwrap();
    assert!(stopping.stopping && stopping.phase == Phase::Launched);
    assert!(tool_secret(&db, id).await.is_err());
    let ack = Client::StopAck {
        run_id: id,
        command_id: stop_id,
    };
    assert!(next(&db, id).await == ack);
    confirmed(&db, &ack).await.unwrap();
    assert!(matches!(
        respond(&db, &reply(id, a, false)).await.unwrap(),
        ResponseState::Responded(true)
    ));
    let ResponseState::Send(mut c) = respond(&db, &reply(id, c, true)).await.unwrap() else {
        panic!()
    };
    assert!(!c.authorize(&db).await.unwrap());
    responded(&db, &c, false).await.unwrap();
    let mut forced = due_denial(&db, id, false).await.unwrap().unwrap();
    assert!(!forced.authorize(&db).await.unwrap());
    responded(&db, &forced, false).await.unwrap();
    assert_eq!(get(&db, id).await.phase, Phase::Launched);
    append(&db, id, end(Outcome::Canceled)).await.unwrap();
    acknowledge(&db, id, 1, false, true).await.unwrap();
    assert!(
        next(&db, id).await
            == Client::ResponseAck {
                run_id: id,
                approval_id: a,
                allowed: true
            }
    );
}

#[tokio::test]
async fn each_confirmed_cursor_grants_exactly_one_prompt_before_turn_started() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let prompt = |message_id| Job::Input {
        run_id: id,
        message_id,
        mode: InputMode::Prompt,
        body: "next".into(),
        notices: vec![],
    };
    for _ in 0..2 {
        let cursor = append(&db, id, end(Outcome::Succeeded)).await.unwrap();
        assert_eq!(
            acknowledge(&db, id, cursor, true, true).await.unwrap(),
            Ack::Continue
        );
        assert_eq!(
            append(&db, id, ready(&db, &s).await).await,
            Err(Error::JournalConflict)
        );
        let message_id = Uuid::new_v4();
        let message = prompt(message_id);
        let (a, b) = tokio::try_join!(input(&db, &message), input(&db, &message)).unwrap();
        assert!(matches!(
            (a, b),
            (Input::Deliver, Input::Pending) | (Input::Pending, Input::Deliver)
        ));
        assert_eq!(input(&db, &message).await.unwrap(), Input::Pending);
        let state = get(&db, id).await;
        assert!(state.prompt_claimed && !state.waiting_for_prompt());
        let other = prompt(Uuid::new_v4());
        assert_eq!(input(&db, &other).await, Err(Error::JournalConflict));
        delivered(&db, id, message_id).await.unwrap();
        assert_eq!(input(&db, &message).await.unwrap(), Input::Delivered);
        assert_eq!(input(&db, &other).await, Err(Error::JournalConflict));
        for replacement in [None, Some(cursor + 1)] {
            assert!(
                sqlx::query("UPDATE command SET prompt_after=? WHERE id=?")
                    .bind(replacement)
                    .bind(message_id.to_string())
                    .execute(db.pool())
                    .await
                    .is_err()
            );
        }
        let claim: i64 = sqlx::query_scalar("SELECT prompt_after FROM command WHERE id=?")
            .bind(message_id.to_string())
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(claim, cursor);
        let receipt = next(&db, id).await;
        confirmed(&db, &receipt).await.unwrap();
        append(&db, id, ready(&db, &s).await).await.unwrap();
    }
}

#[tokio::test]
async fn a_prompt_in_flight_during_a_crash_is_never_reissued() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    append(&db, id, end(Outcome::Succeeded)).await.unwrap();
    acknowledge(&db, id, 1, true, true).await.unwrap();
    let job = Job::Input {
        run_id: id,
        message_id: Uuid::new_v4(),
        mode: InputMode::Prompt,
        body: "next".into(),
        notices: vec![],
    };
    assert_eq!(input(&db, &job).await.unwrap(), Input::Deliver);
    db.pool().close().await;
    let db = Store::open(db.dir()).await.unwrap();
    let _lock = db.try_lock().unwrap();
    recover(&db).await.unwrap();
    assert_eq!(input(&db, &job).await.unwrap(), Input::Pending);
    assert!(
        next(&db, id).await
            == Client::Event {
                run_id: id,
                seq: 2,
                event: end(Outcome::Interrupted)
            }
    );
}

async fn granted(
    db: &Store,
    id: Uuid,
    approval_id: Uuid,
    native: &str,
    expires_at: i64,
) -> Response {
    append(db, id, ask(approval_id, native, expires_at))
        .await
        .unwrap();
    let ResponseState::Send(claim) = respond(db, &reply(id, approval_id, true)).await.unwrap()
    else {
        panic!()
    };
    claim
}

#[tokio::test]
async fn stop_or_revocation_before_native_submission_fences_even_a_claimed_allow() {
    for revoked in [false, true] {
        let (_tmp, db, s) = fixture().await;
        let id = s.run_id;
        boot(&db, &s).await;
        let a = Uuid::new_v4();
        let mut claim = granted(&db, id, a, "pending", i64::MAX).await;
        assert_eq!(
            responded(&db, &claim, true).await,
            Err(Error::JournalConflict)
        );
        if revoked {
            assert!(due_denial(&db, id, true).await.unwrap().is_none());
        } else {
            stop(&db, id, Uuid::new_v4()).await.unwrap();
        }
        assert!(get(&db, id).await.stopping);
        assert!(!claim.authorize(&db).await.unwrap());
        assert_eq!(
            responded(&db, &claim, true).await,
            Err(Error::JournalConflict)
        );
        responded(&db, &claim, false).await.unwrap();
        assert!(matches!(
            respond(&db, &reply(id, a, true)).await.unwrap(),
            ResponseState::Responded(false)
        ));
        assert!(tool_secret(&db, id).await.is_err());
    }
}

#[tokio::test]
async fn a_stop_during_native_submission_preserves_what_the_runtime_accepted() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let a = Uuid::new_v4();
    let mut claim = granted(&db, id, a, "pending", i64::MAX).await;
    assert!(claim.authorize(&db).await.unwrap());
    assert_eq!(claim.authorize(&db).await, Err(Error::JournalConflict));
    let stop_id = Uuid::new_v4();
    stop(&db, id, stop_id).await.unwrap();
    responded(&db, &claim, true).await.unwrap();
    assert!(matches!(
        respond(&db, &reply(id, a, false)).await.unwrap(),
        ResponseState::Responded(true)
    ));
    confirmed(
        &db,
        &Client::StopAck {
            run_id: id,
            command_id: stop_id,
        },
    )
    .await
    .unwrap();
    acknowledge(&db, id, 1, false, true).await.unwrap();
    assert!(
        next(&db, id).await
            == Client::ResponseAck {
                run_id: id,
                approval_id: a,
                allowed: true
            }
    );
}

#[tokio::test]
async fn an_unsubmitted_claim_cannot_act_after_a_terminal_event() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let mut claim = granted(&db, id, Uuid::new_v4(), "late", i64::MAX).await;
    append(&db, id, end(Outcome::Failed)).await.unwrap();
    assert_eq!(claim.authorize(&db).await, Err(Error::JournalConflict));
    assert_eq!(
        responded(&db, &claim, false).await,
        Err(Error::JournalConflict)
    );
    acknowledge(&db, id, 2, false, false).await.unwrap();
    assert_eq!(claim.authorize(&db).await, Err(Error::JournalConflict));
    assert!(pending(&db, id).await.unwrap().is_none());
}

#[tokio::test]
async fn expiry_between_claim_and_submission_denies_only_unsubmitted_approvals() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let a = Uuid::new_v4();
    let deadline = now_ms() + 1000;
    let mut earlier = granted(&db, id, a, "submitted", deadline).await;
    let mut later = granted(&db, id, Uuid::new_v4(), "waiting", deadline).await;
    assert!(earlier.authorize(&db).await.unwrap());
    while now_ms() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(
            (deadline - now_ms()).max(1) as u64,
        ))
        .await;
    }
    assert!(!later.authorize(&db).await.unwrap());
    assert_eq!(
        responded(&db, &later, true).await,
        Err(Error::JournalConflict)
    );
    responded(&db, &later, false).await.unwrap();
    responded(&db, &earlier, true).await.unwrap();
    assert!(matches!(
        respond(&db, &reply(id, a, false)).await.unwrap(),
        ResponseState::Responded(true)
    ));
}

#[tokio::test]
async fn notices_are_home_context_and_never_change_the_input_or_claim_a_second_turn() {
    use akaito_protocol::{ActorKind, RecentMessage};

    let (_tmp, db, home) = fixture().await;
    let worker = worker(home.repository_id);
    for s in [worker, home] {
        boot(&db, &s).await;
        let id = s.run_id;
        let message_id = Uuid::new_v4();
        let message = |mode, text: Option<&str>| Job::Input {
            run_id: id,
            message_id,
            mode,
            body: "그대로".into(),
            notices: text
                .into_iter()
                .map(|v| RecentMessage {
                    role: ActorKind::System,
                    name: "Akaito".into(),
                    text: v.into(),
                })
                .collect(),
        };
        let steer = message(InputMode::Steer, None);
        assert_eq!(
            input(&db, &message(InputMode::Steer, Some("new"))).await,
            Err(Error::InvalidData)
        );
        assert_eq!(input(&db, &steer).await.unwrap(), Input::Deliver);
        let prompt = message(InputMode::Prompt, Some("complete"));
        assert_eq!(input(&db, &prompt).await, Err(Error::JournalConflict));
        append(&db, id, end(Outcome::Succeeded)).await.unwrap();
        acknowledge(&db, id, 1, true, true).await.unwrap();
        if s.role == Role::Worker {
            assert_eq!(input(&db, &prompt).await, Err(Error::JournalConflict));
            assert!(get(&db, id).await.waiting_for_prompt());
            assert_eq!(
                input(&db, &message(InputMode::Prompt, None)).await.unwrap(),
                Input::Deliver
            );
            assert_eq!(input(&db, &prompt).await, Err(Error::JournalConflict));
        } else {
            assert_eq!(input(&db, &prompt).await.unwrap(), Input::Deliver);
            let changed = message(InputMode::Prompt, Some("other"));
            assert_eq!(input(&db, &changed).await.unwrap(), Input::Pending);
            delivered(&db, id, message_id).await.unwrap();
            assert_eq!(input(&db, &changed).await.unwrap(), Input::Delivered);
            let (body, claim): (String, i64) =
                sqlx::query_as("SELECT payload, prompt_after FROM command WHERE id = ?")
                    .bind(message_id.to_string())
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            assert_eq!(body, r#"{"body":"그대로"}"#);
            assert_eq!(claim, 1);
        }
    }
}

#[tokio::test]
async fn withdrawal_closes_a_racing_claim_without_inventing_a_receipt() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let a = Uuid::new_v4();
    let mut claim = granted(&db, id, a, "first", i64::MAX).await;
    assert!(claim.authorize(&db).await.unwrap());
    let withdraw = RuntimeEvent::RequestWithdrawn { approval_id: a };
    append(&db, id, withdraw.clone()).await.unwrap();
    assert_eq!(append(&db, id, withdraw).await, Err(Error::JournalConflict));
    assert_eq!(
        responded(&db, &claim, true).await,
        Err(Error::JournalConflict)
    );
    assert!(tool_secret(&db, id).await.is_ok());
    acknowledge(&db, id, 2, false, true).await.unwrap();
    assert!(pending(&db, id).await.unwrap().is_none());
    let b = Uuid::new_v4();
    let mut later = granted(&db, id, b, "second", i64::MAX).await;
    assert!(later.authorize(&db).await.unwrap());
    responded(&db, &later, true).await.unwrap();
    acknowledge(&db, id, 3, false, true).await.unwrap();
    assert!(
        matches!(pending(&db,id).await.unwrap(), Some(Client::ResponseAck{approval_id,allowed:true,..}) if approval_id==b)
    );
    append(&db, id, end(Outcome::Succeeded)).await.unwrap();
    assert_eq!(
        acknowledge(&db, id, 4, true, true).await.unwrap(),
        Ack::Continue
    );
}
