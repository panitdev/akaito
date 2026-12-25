use akaito_protocol::MAX_FRAME_BYTES;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::protocol::frame::{
    Frame,
    coding::{Data, OpCode},
};

use super::*;

// Drive the real HTTP upgrade so the client cannot sanitize duplicate
// headers or malformed challenges before they reach the route.
async fn rejected(app: &Instance, path: &str, host: &str, extra: &str, expected: u16) {
    let mut tcp = TcpStream::connect(app.addr).await.unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n\r\n"
    );
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut status = [0; 12];
    timeout(Duration::from_secs(3), tcp.read_exact(&mut status))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&status, format!("HTTP/1.1 {expected}").as_bytes());
}

#[tokio::test]
async fn upgrades_require_the_configured_host_no_browser_context_and_no_query() {
    let app = Instance::start().await;
    let host = app.addr.to_string();
    let nonce = "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==";
    let valid = format!("Connection: Upgrade\r\n{nonce}");
    rejected(&app, LINK_PATH, "wrong.invalid", &valid, 403).await;
    for path in [format!("{LINK_PATH}?"), format!("{LINK_PATH}?token=x")] {
        rejected(&app, &path, &host, &valid, 400).await;
    }
    for header in [
        format!("Origin: http://{host}"),
        "Origin: https://other.invalid".into(),
        "Origin: null".into(),
        "Cookie: pyratite_session=x".into(),
        "Authorization: Bearer x".into(),
    ] {
        rejected(&app, LINK_PATH, &host, &format!("{valid}\r\n{header}"), 403).await;
    }
    for extra in [
        "Connection: upgrade".into(),
        "Connection: upgrade\r\nSec-WebSocket-Key: x".into(),
        "Connection: upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZR==".into(),
        format!("{valid}\r\n{nonce}"),
        format!("{valid}\r\nSec-WebSocket-Version: 12"),
        format!("{valid}\r\nUpgrade: h2c"),
        format!("Connection: not-an-upgrade\r\n{nonce}"),
        format!("Connection: close, Upgrade\r\n{nonce}"),
        format!("Connection: Upgrade, Upgrade\r\n{nonce}"),
        format!("{valid}\r\nContent-Length: 3"),
    ] {
        rejected(&app, LINK_PATH, &host, &extra, 400).await;
    }
}

#[tokio::test]
async fn protocol_failures_reveal_only_a_stable_error_and_end_the_link() {
    let app = Instance::start().await;
    for (frame, code) in [
        (Message::binary(vec![1, 2]), Code::InvalidInput),
        (
            Message::text(r#"{"v":99,"message":{}}"#),
            Code::UnsupportedVersion,
        ),
        (
            Message::text(r#"{"v":1,"message":{"type":"ack"}}"#),
            Code::InvalidInput,
        ),
        (
            Message::text(
                r#"{"v":1,"message":{"type":"pair","code":"private","name":"one","name":"two"}}"#,
            ),
            Code::InvalidInput,
        ),
        (
            Message::text(
                r#"{"v":1,"message":{"type":"pair","code":"private","name":"one","workspace_id":"foreign"}}"#,
            ),
            Code::InvalidInput,
        ),
        (
            Message::text(format!(
                r#"{{"v":1,"message":{{"type":"pair","code":"private","name":"{}"}}}}"#,
                "한".repeat(121)
            )),
            Code::TooLarge,
        ),
    ] {
        let mut socket = app.connect().await;
        socket.send(frame).await.unwrap();
        assert!(read(&mut socket).await == Server::Error { code });
        closed(&mut socket).await;
    }
}

#[tokio::test]
async fn both_oversized_frames_and_fragmented_messages_close_without_processing() {
    let app = Instance::start().await;
    let mut socket = app.connect().await;
    let mut header = vec![0x81, 0xff]; // masked text, 64-bit length
    header.extend_from_slice(&(MAX_FRAME_BYTES as u64 + 1).to_be_bytes());
    header.extend_from_slice(&[0; 4]);
    socket.get_mut().write_all(&header).await.unwrap();
    closed(&mut socket).await;

    let mut socket = app.connect().await;
    for (n, opcode, end) in [
        (MAX_FRAME_BYTES, Data::Text, false),
        (1, Data::Continue, true),
    ] {
        socket
            .send(Message::Frame(Frame::message(
                vec![b' '; n],
                OpCode::Data(opcode),
                end,
            )))
            .await
            .unwrap();
    }
    closed(&mut socket).await;
}

#[tokio::test]
async fn pings_are_answered_but_control_floods_cannot_hold_a_slot() {
    let app = Instance::start().await;
    let mut socket = app.connect().await;
    socket.send(Message::Ping(vec![1].into())).await.unwrap();
    assert!(matches!(socket.next().await, Some(Ok(Message::Pong(data))) if data.as_ref() == [1]));
    for _ in 0..8 {
        socket.send(Message::Pong(vec![2].into())).await.unwrap();
    }
    assert!(read(&mut socket).await == Server::Error { code: Code::Busy });
    closed(&mut socket).await;
}

#[tokio::test]
async fn excess_connections_and_pairing_guesses_are_bounded_across_sockets() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    for _ in 1..20 {
        let mut socket = app.connect().await;
        denied(&mut socket, pair("BBBB-CCCC"), Code::Unauthorized).await;
        closed(&mut socket).await;
    }
    let mut socket = app.connect().await;
    denied(&mut socket, pair("BBBB-CCCC"), Code::Busy).await;
    closed(&mut socket).await;
    let mut held = vec![app.ready(&machine).await];
    for _ in 1..64 {
        held.push(app.connect().await);
    }
    rejected(
        &app,
        LINK_PATH,
        &app.addr.to_string(),
        "Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
        503,
    )
    .await;
    assert!(request(&mut held[0], poll()).await == Server::Work { job: Job::Idle {} });
}
