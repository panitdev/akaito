use super::*;
use akaito_protocol::LocalCursor;

// Keep all but one connection checked out so both ANALYZE and SQLite's
// instruction budget apply to the whole check, including prepared statements.
async fn bounded_replay(db: &Store, check: impl AsyncFn()) {
    let mut reserved = Vec::new();
    for _ in 1..db.pool().options().get_max_connections() {
        reserved.push(db.pool().acquire().await.unwrap());
    }
    for analyze in [false, true] {
        if analyze {
            sqlx::query("ANALYZE").execute(db.pool()).await.unwrap();
        }
        let mut steps = 0;
        db.pool()
            .acquire()
            .await
            .unwrap()
            .lock_handle()
            .await
            .unwrap()
            .set_progress_handler(100, move || {
                steps += 100;
                steps < 10_000
            });
        check().await;
        db.pool()
            .acquire()
            .await
            .unwrap()
            .lock_handle()
            .await
            .unwrap()
            .remove_progress_handler();
    }
}

#[tokio::test]
async fn replay_seeks_past_closed_runs_and_incomplete_attempts_on_each_page() {
    let (_tmp, db, s) = fixture().await;
    // The first 4,000 runs have confirmed stops, undelivered inputs and
    // unanswered requests. Another 4,000 still need their stop receipts sent.
    sqlx::raw_sql(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<8000)
         INSERT INTO run (workspace_id,id,secret,stopping)
         SELECT workspace_id,printf('00000000-0000-0000-0000-%012x',x),randomblob(32),1
         FROM machine,n ORDER BY x;
         UPDATE run SET phase='terminal';
         INSERT INTO command (workspace_id,id,run_id,kind,payload,completed,acked)
         SELECT workspace_id,id,id,'stop','{}',1,rowid<=4000 FROM run;
         INSERT INTO command (workspace_id,id,run_id,kind,payload,completed,delivered)
         SELECT workspace_id,'input-'||id,id,'input','{}',rowid%2,CASE WHEN rowid%2 THEN 0 END
         FROM run WHERE rowid<=4000;
         INSERT INTO approval (workspace_id,id,run_id,native_id,expires_at)
         SELECT workspace_id,'request-'||id,id,'request',1 FROM run WHERE rowid<=4000;
         INSERT INTO command (workspace_id,id,run_id,kind,payload)
         SELECT workspace_id,id,run_id,'respond','{}' FROM approval;",
    )
    .execute(db.pool())
    .await
    .unwrap();

    let unknown = worker(s.repository_id);
    boot(&db, &unknown).await;
    append(&db, unknown.run_id, end(Outcome::Unknown))
        .await
        .unwrap();
    acknowledge(&db, unknown.run_id, 1, false, false)
        .await
        .unwrap();
    start(&db, &s).await.unwrap();
    let stopped = Uuid::new_v4();
    let command_id = Uuid::new_v4();
    stop(&db, stopped, command_id).await.unwrap();
    let mut active = [
        LocalCursor {
            run_id: unknown.run_id,
            through: 1,
            acked: 1,
            active: true,
        },
        LocalCursor {
            run_id: s.run_id,
            through: 0,
            acked: 0,
            active: true,
        },
        LocalCursor {
            run_id: stopped,
            through: 1,
            acked: 0,
            active: true,
        },
    ];
    active.sort_by_key(|cursor| cursor.run_id);

    bounded_replay(&db, async || {
        for (after, first) in [(None, 4001), (Some(Uuid::from_u128(7000)), 7001)] {
            let closed = page(&db, after).await.unwrap();
            assert_eq!(closed.len(), PAGE_SIZE);
            for (i, cursor) in closed.iter().enumerate() {
                assert_eq!(cursor.run_id, Uuid::from_u128(first + i as u128));
                assert!(!cursor.active);
            }
        }
        assert_eq!(
            page(&db, Some(Uuid::from_u128(8000))).await.unwrap(),
            active
        );
        assert!(pending(&db, unknown.run_id).await.unwrap().is_none());
        assert!(pending(&db, Uuid::from_u128(4000)).await.unwrap().is_none());
        assert!(matches!(
            next(&db, s.run_id).await,
            Client::StartAck { command_id, .. } if command_id == s.command_id
        ));
        assert!(
            next(&db, stopped).await
                == Client::StopAck {
                    run_id: stopped,
                    command_id
                }
        );
    })
    .await;
}

#[tokio::test]
async fn response_waits_for_its_event_without_reading_other_runs_spools() {
    let (_tmp, db, s) = fixture().await;
    // Retain 400 events on each of ten other runs, ahead of the target event.
    sqlx::raw_sql(
        r#"WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<10)
           INSERT INTO run (workspace_id,id,secret,stopping)
           SELECT workspace_id,printf('00000000-0000-0000-0000-%012x',x),randomblob(32),1
           FROM machine,n;
           WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<400)
           INSERT INTO run_event (workspace_id,run_id,seq,payload)
           SELECT workspace_id,id,x,'{"type":"text_delta","text":"other"}' FROM run,n ORDER BY x;
           UPDATE run SET phase='terminal';"#,
    )
    .execute(db.pool())
    .await
    .unwrap();

    let run_id = s.run_id;
    boot(&db, &s).await;
    let approval_id = Uuid::new_v4();
    let request = RuntimeEvent::RequestPending {
        approval_id,
        native_id: "request".into(),
        kind: "file".into(),
        summary: "Edit?".into(),
        expires_at: 1,
    };
    append(&db, run_id, request.clone()).await.unwrap();
    let mut denial = due_denial(&db, run_id, false).await.unwrap().unwrap();
    assert!(!denial.authorize(&db).await.unwrap());
    responded(&db, &denial, false).await.unwrap();
    bounded_replay(&db, async || {
        let cursors = page(&db, None).await.unwrap();
        assert_eq!(cursors.len(), 11);
        assert!(
            cursors[..10]
                .iter()
                .all(|c| !c.active && c.through == 400 && c.acked == 0)
        );
        assert!(
            next(&db, run_id).await
                == Client::Event {
                    run_id,
                    seq: 1,
                    event: request.clone()
                }
        );
    })
    .await;
    acknowledge(&db, run_id, 1, false, true).await.unwrap();

    // A terminal cursor with several outstanding receipts appears just once.
    // Inputs go first in insertion order, even ahead of an earlier response.
    let messages = [Uuid::from_u128(102), Uuid::from_u128(101)];
    for message_id in messages {
        let job = Job::Input {
            run_id,
            message_id,
            mode: InputMode::Steer,
            body: "go".into(),
            notices: vec![],
        };
        assert_eq!(input(&db, &job).await.unwrap(), Input::Deliver);
        delivered(&db, run_id, message_id).await.unwrap();
    }
    finish(&db, run_id).await;
    let after = Some(Uuid::from_u128(10));
    for expected in [
        Client::InputAck {
            run_id,
            message_id: messages[0],
        },
        Client::InputAck {
            run_id,
            message_id: messages[1],
        },
        Client::ResponseAck {
            run_id,
            approval_id,
            allowed: false,
        },
    ] {
        let cursors = page(&db, after).await.unwrap();
        assert_eq!(cursors.len(), 1);
        assert!(!cursors[0].active && cursors[0].run_id == run_id);
        assert!(next(&db, run_id).await == expected);
        confirmed(&db, &expected).await.unwrap();
    }
    assert!(page(&db, after).await.unwrap().is_empty());
}
