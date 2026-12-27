use akaito_protocol::{Role, Runtime, RuntimeEvent, Start};
use serde_json::json;
use std::{
    io::{Write, pipe},
    os::fd::OwnedFd,
};
use uuid::Uuid;

use super::super::{Context, Session, Turn};
use super::*;

#[tokio::test]
async fn withdrawal_while_stdin_is_full_preempts_both_decisions() {
    for (allow, fragment) in [(true, false), (false, false), (true, true)] {
        let (_hold, writer) = pipe().unwrap();
        let (reader, mut peer) = pipe().unwrap();
        let mut input = ChildStdin::from_std(OwnedFd::from(writer).into()).unwrap();
        let output = ChildStdout::from_std(OwnedFd::from(reader).into()).unwrap();
        let mut partial = Vec::new();
        if fragment {
            // The outer select already read part of the withdrawal.
            input.write_all(b"ready\n").await.unwrap();
            partial.extend_from_slice(br#"{"method":"serverRequest/resolved","#);
        } else {
            // Fill stdin and leave the read end open without consuming any decision.
            while rustix::io::write(&input, &[0u8; 4096]).is_ok() {}
            assert_eq!(
                rustix::io::write(&input, b"x"),
                Err(rustix::io::Errno::AGAIN)
            );
        }
        let (context, mut events) = Context::new(
            Start {
                command_id: Uuid::new_v4(),
                run_id: Uuid::new_v4(),
                repository_id: Uuid::new_v4(),
                session_id: Uuid::new_v4(),
                department_id: Uuid::new_v4(),
                department_name: "Dept".into(),
                actor_id: Uuid::new_v4(),
                actor_name: "Agent".into(),
                runtime: Runtime::Codex,
                role: Role::Coordinator,
                issue: None,
                origin_message_id: None,
                prompt: "Test".into(),
                recent: vec![],
                last_result: None,
            },
            "/project".into(),
            None,
            false,
            "/relay".into(),
            "/socket".into(),
        )
        .unwrap();
        let mut session = Session {
            context,
            pipe: Pipe {
                input,
                output: BufReader::new(output),
                partial,
            },
            sequence: 0,
            thread: Some("thread".into()),
            turn: Some(
                Turn::start(&json!({"id":"turn","status":"inProgress","items":[]})).unwrap(),
            ),
            ready: None,
            early: Default::default(),
            turns: Default::default(),
            requests: Default::default(),
            seen: Default::default(),
            mcp_offered: Default::default(),
        };
        let params = json!({
            "threadId":"thread","turnId":"turn","itemId":"cmd",
            "startedAtMs":crate::now_ms(),"cwd":"/project","command":"true"
        });
        session
            .request("item/commandExecution/requestApproval", &json!(1), &params)
            .await
            .unwrap();
        let Some(RuntimeEvent::RequestPending {
            native_id,
            approval_id,
            ..
        }) = events.recv().await
        else {
            panic!("no pending request")
        };
        let mut decision = std::pin::pin!(session.respond(&native_id, allow));
        assert!(futures_util::poll!(&mut decision).is_pending());
        if fragment {
            peer.write_all(b"\"params\":{\"threadId\":\"thread\",\"requestId\":1}}\n")
                .unwrap();
        } else {
            writeln!(
            peer,
            "{}",
            json!({"method":"serverRequest/resolved","params":{"threadId":"thread","requestId":1}})
        )
        .unwrap();
        }
        assert_eq!(
            timeout(Duration::from_secs(1), decision).await.unwrap(),
            Err(Error::TooLate)
        );
        assert!(
            matches!(events.try_recv(),Ok(RuntimeEvent::RequestWithdrawn{approval_id:id}) if id==approval_id)
        );
    }
}
