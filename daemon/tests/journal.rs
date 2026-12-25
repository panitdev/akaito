use akaito_daemon::{Error, Pairing, Store, journal::*, now_ms};
use akaito_protocol::{
    Checkout, Client, InputMode, IssueContext, Job, MAX_TEXT_CHARS, Outcome, PAGE_SIZE, Role,
    Runtime, RuntimeEvent, Secret, Start,
};
use tempfile::{TempDir, tempdir};
use uuid::Uuid;

#[path = "journal/delivery.rs"]
mod delivery;
#[path = "journal/recovery.rs"]
mod recovery;
#[path = "journal/replay.rs"]
mod replay;

fn home(repository_id: Uuid) -> Start {
    Start {
        command_id: Uuid::new_v4(),
        run_id: Uuid::new_v4(),
        repository_id,
        session_id: Uuid::new_v4(),
        department_id: Uuid::new_v4(),
        department_name: "개발".into(),
        actor_id: Uuid::new_v4(),
        actor_name: "개발".into(),
        runtime: Runtime::Fake,
        role: Role::Coordinator,
        issue: None,
        origin_message_id: None,
        prompt: "Inspect the change".into(),
        recent: vec![],
        last_result: None,
    }
}

fn worker(repository_id: Uuid) -> Start {
    Start {
        role: Role::Worker,
        issue: Some(IssueContext {
            id: Uuid::new_v4(),
            worktree_id: Uuid::new_v4(),
            number: 17,
            title: "테스트".into(),
            body: "Check it".into(),
        }),
        ..home(repository_id)
    }
}

fn retry(start: &Start) -> Start {
    Start {
        command_id: Uuid::new_v4(),
        run_id: Uuid::new_v4(),
        ..start.clone()
    }
}

async fn fixture() -> (TempDir, Store, Start) {
    let tmp = tempdir().unwrap();
    let db = Store::open(&tmp.path().join("db")).await.unwrap();
    let workspace_id = Uuid::new_v4();
    db.save_pairing(&Pairing {
        workspace_id,
        daemon_id: Uuid::new_v4(),
        origin: "https://example.invalid".to_owned(),
        token: Secret([5; 32]),
    })
    .await
    .unwrap();
    let repository = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO repository VALUES (?, ?, '/never', '/never/.git', 'HEAD', 'test', NULL)",
    )
    .bind(workspace_id.to_string())
    .bind(repository.to_string())
    .execute(db.pool())
    .await
    .unwrap();
    (tmp, db, home(repository))
}

async fn boot(db: &Store, s: &Start) -> Launch {
    start(db, s).await.unwrap();
    launch(db, s.run_id, s.command_id, true)
        .await
        .unwrap()
        .unwrap()
}

async fn ready(db: &Store, s: &Start) -> RuntimeEvent {
    let id = s
        .issue
        .as_ref()
        .map_or(s.session_id, |issue| issue.worktree_id);
    let checkout = s.issue.as_ref().map(|_| Checkout {
        base_revision: "base".to_owned(),
        branch: format!("akaito/{id}"),
    });
    sqlx::query("UPDATE checkout SET state='ready',base_revision='base',branch=? WHERE id=?")
        .bind(checkout.as_ref().map(|c| &c.branch))
        .bind(id.to_string())
        .execute(db.pool())
        .await
        .unwrap();
    RuntimeEvent::TurnStarted {
        checkout,
        native_ref: Some("opaque".into()),
        history_lost: false,
        can_steer: true,
    }
}

async fn next(db: &Store, id: Uuid) -> Client {
    pending(db, id).await.unwrap().unwrap()
}

async fn get(db: &Store, id: Uuid) -> State {
    state(db, id).await.unwrap().unwrap()
}

fn end(outcome: Outcome) -> RuntimeEvent {
    RuntimeEvent::TurnFinished {
        outcome,
        native_stop_reason: None,
        result: String::new(),
    }
}

async fn finish(db: &Store, id: Uuid) {
    let seq = append(db, id, end(Outcome::Succeeded)).await.unwrap();
    assert_eq!(
        acknowledge(db, id, seq, false, true).await.unwrap(),
        Ack::Closed
    );
}

#[tokio::test]
async fn validated_start_is_stable_before_ack_and_only_granted_once() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    let mut invalid = s.clone();
    invalid.role = Role::Worker;
    assert_eq!(start(&db, &invalid).await, Err(Error::InvalidData));
    assert_eq!(
        start(&db, &home(Uuid::new_v4())).await,
        Err(Error::Repository)
    );
    assert!(page(&db, None).await.unwrap().is_empty());
    let (a, b) = tokio::join!(start(&db, &s), start(&db, &s));
    assert_eq!(a.unwrap().phase, Phase::Journaled);
    assert_eq!(a, b);
    assert!(tool_secret(&db, id).await.is_err());
    let frame = next(&db, id).await;
    let Client::StartAck {
        secret, command_id, ..
    } = &frame
    else {
        panic!()
    };
    assert_eq!(*command_id, s.command_id);
    assert!(secret != &Secret([5; 32]));
    let mut changed = s.clone();
    changed.actor_name = "Other".into();
    assert_eq!(start(&db, &changed).await, Err(Error::JournalConflict));
    changed = s.clone();
    changed.run_id = Uuid::new_v4();
    assert_eq!(start(&db, &changed).await, Err(Error::JournalConflict));
    assert_eq!(
        stop(&db, id, s.command_id).await,
        Err(Error::JournalConflict)
    );

    db.pool().close().await;
    let db = Store::open(db.dir()).await.unwrap();
    let _lock = db.try_lock().unwrap();
    recover(&db).await.unwrap();
    // The server can be running at cursor zero after a lost Launch reply.
    assert_eq!(
        acknowledge(&db, id, 0, false, false).await.unwrap(),
        Ack::Stored
    );
    assert!(next(&db, id).await == frame);
    let (a, b) = tokio::try_join!(
        launch(&db, id, s.command_id, true),
        launch(&db, id, s.command_id, true)
    )
    .unwrap();
    assert_ne!(a.is_some(), b.is_some());
    let claim = a.or(b).unwrap();
    assert!(claim.start == s && !claim.used && claim.native_ref.is_none());
    assert!(tool_secret(&db, id).await.unwrap() == *secret);
    assert_eq!(start(&db, &s).await.unwrap().phase, Phase::Launched);
    assert!(launch(&db, id, s.command_id, false).await.is_err());
    assert!(pending(&db, id).await.unwrap().is_none());
    finish(&db, id).await;
    assert!(tool_secret(&db, id).await.is_err());
    assert!(launch(&db, id, s.command_id, true).await.unwrap().is_none());
    assert_eq!(start(&db, &s).await.unwrap().phase, Phase::Terminal);
    assert!(page(&db, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn immutable_binding_reserves_home_and_issue_and_resumes_only_the_same_session() {
    let (_tmp, db, h) = fixture().await;
    let s = worker(h.repository_id);
    let mut other = retry(&s);
    other.session_id = Uuid::new_v4();
    other.actor_id = Uuid::new_v4();
    let (a, b) = tokio::join!(start(&db, &s), start(&db, &other));
    assert_ne!(a.is_ok(), b.is_ok());
    let (s, other) = if a.is_ok() { (s, other) } else { (other, s) };
    let id = s.run_id;
    assert_eq!(state(&db, other.run_id).await.unwrap(), None);
    let claim = boot(&db, &s).await;
    assert!(!claim.used);
    boot(&db, &h).await;
    let turn = ready(&db, &s).await;
    let wrong = ready(&db, &h).await;
    assert_eq!(
        append(&db, id, wrong.clone()).await,
        Err(Error::JournalConflict)
    );
    assert_eq!(append(&db, id, turn).await.unwrap(), 1);
    assert_eq!(append(&db, h.run_id, wrong).await.unwrap(), 1);
    append(&db, id, end(Outcome::Succeeded)).await.unwrap();
    assert_eq!(start(&db, &other).await, Err(Error::JournalConflict));
    assert_eq!(
        acknowledge(&db, id, 2, false, true).await.unwrap(),
        Ack::Closed
    );

    for field in 0..6 {
        let mut changed = retry(&s);
        match field {
            0 => changed.runtime = Runtime::Codex,
            1 => changed.actor_id = Uuid::new_v4(),
            2 => changed.department_id = Uuid::new_v4(),
            3 => changed.issue.as_mut().unwrap().id = Uuid::new_v4(),
            4 => changed.issue.as_mut().unwrap().worktree_id = Uuid::new_v4(),
            _ => {
                changed.role = Role::Coordinator;
                changed.issue = None;
            }
        }
        assert_eq!(start(&db, &changed).await, Err(Error::JournalConflict));
    }
    let mut again = retry(&s);
    again.actor_name = "Renamed".into();
    let claim = boot(&db, &again).await;
    assert!(claim.used);
    assert_eq!(claim.native_ref.as_deref(), Some("opaque"));
    finish(&db, again.run_id).await;
    let claim = boot(&db, &other).await;
    assert!(!claim.used && claim.native_ref.is_none());
    assert!(
        tool_secret(&db, h.run_id).await.unwrap() != tool_secret(&db, other.run_id).await.unwrap()
    );
}

#[tokio::test]
async fn stop_tombstones_and_rejected_launch_have_a_separate_sequenced_cancellation() {
    let (_tmp, db, s) = fixture().await;
    for already_started in [false, true] {
        let s = retry(&s);
        let id = s.run_id;
        let command_id = Uuid::new_v4();
        if already_started {
            start(&db, &s).await.unwrap();
        }
        let stopped = stop(&db, id, command_id).await.unwrap();
        assert!(stopped.stopping && stopped.phase == Phase::Finishing && stopped.through == 1);
        assert_eq!(stop(&db, id, command_id).await.unwrap(), stopped);
        assert_eq!(
            stop(&db, id, Uuid::new_v4()).await,
            Err(Error::JournalConflict)
        );
        let ack = Client::StopAck {
            run_id: id,
            command_id,
        };
        assert!(next(&db, id).await == ack);
        confirmed(&db, &ack).await.unwrap();
        if already_started {
            assert_eq!(start(&db, &s).await.unwrap(), stopped);
            assert!(launch(&db, id, s.command_id, true).await.unwrap().is_none());
        } else {
            assert_eq!(start(&db, &s).await, Err(Error::JournalConflict));
        }
        assert!(
            next(&db, id).await
                == Client::Event {
                    run_id: id,
                    seq: 1,
                    event: end(Outcome::Canceled)
                }
        );
        assert_eq!(
            acknowledge(&db, id, 1, false, false).await.unwrap(),
            Ack::Closed
        );
        assert_eq!(get(&db, id).await.through, 1);
    }
    let id = s.run_id;
    start(&db, &s).await.unwrap();
    assert!(
        launch(&db, id, s.command_id, false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        launch(&db, id, s.command_id, false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(launch(&db, id, s.command_id, true).await.is_err());
    assert!(
        next(&db, id).await
            == Client::Event {
                run_id: id,
                seq: 1,
                event: end(Outcome::Canceled)
            }
    );
    stop(&db, id, Uuid::new_v4()).await.unwrap();
    assert_eq!(get(&db, id).await.through, 1);
}

#[tokio::test]
async fn unpaired_machine_cannot_create_even_a_stop_tombstone() {
    let tmp = tempdir().unwrap();
    let db = Store::open(&tmp.path().join("unpaired")).await.unwrap();
    let s = home(Uuid::new_v4());
    assert!(!can_start(&db).await.unwrap());
    assert_eq!(start(&db, &s).await, Err(Error::InvalidData));
    assert_eq!(
        stop(&db, s.run_id, s.command_id).await,
        Err(Error::InvalidData)
    );
    assert!(page(&db, None).await.unwrap().is_empty());
}
