use std::time::Duration;

use akaito_daemon::{
    Error, Store, driver,
    journal::{self, Phase},
    runtime::fake::Config,
};
use akaito_protocol::{
    Client, ErrorCode, InputMode, Job, Outcome, PAGE_SIZE, RemoteCursor, RunStatus, RuntimeEvent,
    Server,
};
use serde_json::json;
use tokio::time::{Instant, sleep, timeout};
use uuid::Uuid;

#[path = "driver/fixture.rs"]
mod fixture;
use fixture::*;

#[tokio::test]
async fn unpaired_locked_and_rejected_credentials_never_accept_work() {
    let f = Fixture::new().await;
    let unpaired = Store::open(&f.store.dir().with_file_name("other"))
        .await
        .unwrap();
    assert_eq!(
        driver::run(unpaired, Config::load(None).unwrap()).await,
        Err(Error::NotPaired)
    );
    let task = f.run(json!({}));
    let mut peer = f.accept().await;
    assert_eq!(f.run(json!({})).await.unwrap(), Err(Error::Locked));
    peer.send(Server::Error {
        code: ErrorCode::Unauthorized,
    })
    .await;
    f.ends(task, Error::CredentialRejected).await;
}

#[tokio::test]
async fn verifies_both_welcome_ids_even_after_a_successful_login() {
    for workspace in [true, false] {
        let f = Fixture::new().await;
        let task = f.run(json!({}));
        let mut first = f.login().await;
        assert!(first.local(None).await.is_empty());
        drop(first);
        let mut peer = f.accept().await;
        let mut pairing = f.pairing.clone();
        if workspace {
            pairing.workspace_id = Uuid::new_v4();
        } else {
            pairing.daemon_id = Uuid::new_v4();
        }
        peer.send(Server::Welcome {
            workspace_id: pairing.workspace_id,
            daemon_id: pairing.daemon_id,
        })
        .await;
        f.ends(task, Error::PairingMismatch).await;
    }
}

#[tokio::test]
async fn local_registration_is_detected_during_service_and_replayed_on_login() {
    let f = Fixture::new().await;
    let first = f.register("project").await;
    let task = f.run(json!({}));
    let mut peer = f.open(&first, None).await;
    peer.offer(Job::Idle {}).await;
    let second = f.register("저장소").await;
    peer.registration(&second, "저장소").await;
    drop(peer);
    let mut peer = f.open(&first, None).await;
    peer.registration(&second, "저장소").await;
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[path = "driver/recovery.rs"]
mod recovery;

#[path = "driver/live.rs"]
mod live;

#[path = "driver/codex.rs"]
mod codex;
