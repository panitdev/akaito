use std::time::Duration;

use akaito_daemon::{Error, Result, link::Link};
use akaito_protocol::{
    Client, ErrorCode, Job, LINK_PATH, MAX_FRAME_BYTES, Runtime, RuntimeEvent, Secret, Server,
};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        protocol::frame::{
            Frame,
            coding::{Data, OpCode},
        },
    },
};
use uuid::Uuid;

type Peer = WebSocketStream<TcpStream>;
const RUN: Uuid = Uuid::from_u128(1);
const OTHER: Uuid = Uuid::from_u128(2);
const TOKEN: Secret = Secret([123; 32]);
static POLL: Client = Client::Poll {
    can_start: false,
    can_steer: Vec::new(),
};
const IDLE: Server = Server::Work { job: Job::Idle {} };

async fn listener() -> TcpListener {
    TcpListener::bind(("127.0.0.1", 0)).await.unwrap()
}

async fn connected() -> (Link, Peer) {
    let listener = listener().await;
    let host = format!("localhost:{}", listener.local_addr().unwrap().port());
    let origin = format!("http://{host}/");
    let (link, peer) = tokio::join!(Link::connect(&origin), async {
        let (stream, _) = listener.accept().await.unwrap();
        accept_hdr_async(stream, |request: &Request, response: Response| {
            assert!(request.uri() == LINK_PATH);
            assert!(request.headers()["Host"] == host);
            // No Origin, cookies, pairing code, login or authorization headers.
            assert_eq!(request.headers().len(), 5);
            for name in [
                "Host",
                "Connection",
                "Upgrade",
                "Sec-WebSocket-Version",
                "Sec-WebSocket-Key",
            ] {
                assert!(request.headers().contains_key(name));
            }
            Ok(response)
        })
        .await
        .unwrap()
    });
    (link.unwrap(), peer)
}

async fn read(peer: &mut Peer) -> Client {
    let Some(Ok(Message::Text(text))) = peer.next().await else {
        panic!("expected a request");
    };
    Client::decode(&text).unwrap()
}

fn text(reply: &Server) -> Message {
    Message::text(reply.encode().unwrap())
}

async fn exchange(
    link: &mut Link,
    peer: &mut Peer,
    request: &Client,
    reply: Message,
) -> Result<Server> {
    let (result, ()) = tokio::join!(link.request(request), async {
        assert!(read(peer).await == *request);
        peer.send(reply).await.unwrap();
    });
    result
}

async fn closed(link: &mut Link, peer: &mut Peer) {
    assert!(matches!(link.request(&POLL).await, Err(Error::LinkClosed)));
    assert!(matches!(
        timeout(Duration::from_secs(2), peer.next()).await.unwrap(),
        Some(Ok(Message::Close(_)) | Err(_)) | None
    ));
}

#[tokio::test]
async fn rejects_insecure_or_credential_bearing_origins_before_connecting() {
    for origin in [
        "http://192.0.2.1",
        "http://localhost.example",
        "http://[::ffff:127.0.0.1]",
        "http://127.0.0.1/path",
        "https://example.org?token=hidden",
        "https://secret@example.org",
        "https://example.org/#hidden",
        "ws://127.0.0.1",
        "wss://example.org",
    ] {
        assert!(matches!(
            Link::connect(origin).await,
            Err(Error::InvalidOrigin)
        ));
    }
}

#[tokio::test]
async fn never_follows_a_redirect_or_retries_https_as_plaintext() {
    for tls in [false, true] {
        let listener = listener().await;
        let host = listener.local_addr().unwrap();
        let scheme = if tls { "https" } else { "http" };
        let origin = format!("{scheme}://{host}");
        let (result, ()) = tokio::join!(Link::connect(&origin), async {
            let (mut stream, _) = listener.accept().await.unwrap();
            if tls {
                let mut header = [0; 3];
                stream.read_exact(&mut header).await.unwrap();
                assert_eq!(&header[..2], &[22, 3]); // TLS handshake record
            } else {
                let mut buffer = [0; 1024];
                assert!(stream.read(&mut buffer).await.unwrap() > 0);
                let redirect = format!(
                    "HTTP/1.1 302 Found\r\nLocation: ws://{host}/secret\r\nSet-Cookie: private=secret\r\n\r\n"
                );
                stream.write_all(redirect.as_bytes()).await.unwrap();
            }
        });
        let error = result.err().unwrap();
        assert_eq!(error, Error::LinkClosed);
        let message = format!("{error:?} {error}");
        assert!(!message.contains("secret") && !message.contains(&host.to_string()));
        assert!(
            timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn pairing_code_crosses_only_in_text_and_pairing_ends_the_link() {
    let (mut link, mut peer) = connected().await;
    let pair = Client::Pair {
        code: "private-code".into(),
        name: "노트북".into(),
    };
    let paired = Server::Paired {
        workspace_id: RUN,
        daemon_id: OTHER,
        token: TOKEN,
    };
    assert!(
        exchange(&mut link, &mut peer, &pair, text(&paired))
            .await
            .unwrap()
            == paired
    );
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn repeated_requests_use_the_same_socket_and_preserve_server_errors() {
    let (mut link, mut peer) = connected().await;
    let login = Client::Login {
        token: TOKEN,
        runtimes: vec![Runtime::Fake],
    };
    let welcome = Server::Welcome {
        workspace_id: RUN,
        daemon_id: OTHER,
    };
    assert!(
        exchange(&mut link, &mut peer, &login, text(&welcome))
            .await
            .unwrap()
            == welcome
    );
    let busy = Server::Error {
        code: ErrorCode::Busy,
    };
    assert!(
        exchange(&mut link, &mut peer, &POLL, text(&busy))
            .await
            .unwrap()
            == busy
    );
    let (result, ()) = tokio::join!(link.request(&POLL), async {
        assert!(read(&mut peer).await == POLL);
        peer.send(Message::Pong(vec![0].into())).await.unwrap();
        peer.send(Message::Ping(vec![1, 2, 3].into()))
            .await
            .unwrap();
        assert!(
            matches!(peer.next().await, Some(Ok(Message::Pong(bytes))) if bytes == [1, 2, 3][..])
        );
        peer.send(text(&IDLE)).await.unwrap();
    });
    assert!(result.unwrap() == IDLE);
    assert!(matches!(
        exchange(&mut link, &mut peer, &POLL, Message::Close(None)).await,
        Err(Error::LinkClosed)
    ));
    assert!(matches!(peer.next().await, Some(Ok(Message::Close(None)))));
}

#[tokio::test]
async fn reject_invalid_requests_before_transmission() {
    let (mut link, mut peer) = connected().await;
    let invalid = Client::Pair {
        code: "hidden".repeat(12),
        name: "Desk".into(),
    };
    assert!(matches!(
        link.request(&invalid).await,
        Err(Error::InvalidData)
    ));
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn reject_binary_wrong_direction_version_untrusted_data_and_wrong_reply_type() {
    for frame in [
        Message::binary(IDLE.encode().unwrap().into_bytes()),
        Message::text(POLL.encode().unwrap()),
        Message::text(r#"{"v":1,"message":{"type":"work","job":{"type":"idle"}}}"#),
        Message::text(r#"{"v":2,"message":{"type":"work","job":{"type":"idle","path":"secret"}}}"#),
        text(&Server::Ack {}),
    ] {
        let (mut link, mut peer) = connected().await;
        let error = exchange(&mut link, &mut peer, &POLL, frame)
            .await
            .err()
            .unwrap();
        assert_eq!(error, Error::LinkProtocol);
        assert!(!format!("{error:?} {error}").contains("secret"));
        closed(&mut link, &mut peer).await;
    }
}

#[tokio::test]
async fn a_reply_for_another_run_never_confirms_launch_or_events() {
    for (request, reply) in [
        (
            Client::StartAck {
                command_id: OTHER,
                run_id: RUN,
                secret: TOKEN,
            },
            Server::Launch {
                run_id: OTHER,
                launch: true,
            },
        ),
        (
            Client::Event {
                run_id: RUN,
                seq: 1,
                event: RuntimeEvent::TextDelta {
                    text: "안녕".into(),
                },
            },
            Server::EventAck {
                run_id: OTHER,
                cursor: 1,
                turn_continues: false,
            },
        ),
    ] {
        let (mut link, mut peer) = connected().await;
        assert!(matches!(
            exchange(&mut link, &mut peer, &request, text(&reply)).await,
            Err(Error::LinkProtocol)
        ));
        closed(&mut link, &mut peer).await;
    }
}

#[tokio::test]
async fn a_buffered_unsolicited_reply_cannot_satisfy_the_next_request() {
    let (mut link, mut peer) = connected().await;
    let (result, ()) = tokio::join!(link.request(&POLL), async {
        assert!(read(&mut peer).await == POLL);
        peer.feed(text(&IDLE)).await.unwrap();
        peer.send(text(&IDLE)).await.unwrap();
    });
    assert!(result.unwrap() == IDLE);
    assert!(matches!(
        link.request(&POLL).await,
        Err(Error::LinkProtocol)
    ));
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn cancel_after_send_drops_the_socket_without_retry() {
    let (mut link, mut peer) = connected().await;
    tokio::select! {
        _ = link.request(&POLL) => panic!("no response yet"),
        request = read(&mut peer) => assert!(request == POLL),
    }
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn cap_the_frame_before_waiting_for_its_body() {
    let (mut link, mut peer) = connected().await;
    let (result, ()) = tokio::join!(
        timeout(Duration::from_secs(2), link.request(&POLL)),
        async {
            assert!(read(&mut peer).await == POLL);
            let mut header = vec![0x81, 127];
            header.extend_from_slice(&(MAX_FRAME_BYTES as u64 + 1).to_be_bytes());
            peer.get_mut().write_all(&header).await.unwrap();
        }
    );
    assert!(matches!(result.unwrap(), Err(Error::LinkProtocol)));
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn cap_the_whole_message_even_when_fragmented() {
    let (mut link, mut peer) = connected().await;
    for extra in [0, 1] {
        let mut first = IDLE.encode().unwrap().into_bytes();
        first.resize(MAX_FRAME_BYTES / 2, b' ');
        let last = vec![b' '; MAX_FRAME_BYTES / 2 + extra];
        // Leave the oversized message unfinished. Enforce the cap during
        // reassembly, before a complete message can reach the JSON codec.
        let (result, ()) = tokio::join!(
            timeout(Duration::from_secs(5), link.request(&POLL)),
            async {
                assert!(read(&mut peer).await == POLL);
                for (data, opcode, finished) in [
                    (first, Data::Text, false),
                    (last, Data::Continue, extra == 0),
                ] {
                    let frame = Frame::message(data, OpCode::Data(opcode), finished);
                    peer.send(Message::Frame(frame)).await.unwrap();
                }
            }
        );
        let result = result.unwrap();
        if extra == 0 {
            assert!(result.unwrap() == IDLE);
        } else {
            assert!(matches!(result, Err(Error::LinkProtocol)));
        }
    }
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn partial_reply_followed_by_eof_loses_the_connection() {
    let (mut link, mut peer) = connected().await;
    let (result, ()) = tokio::join!(link.request(&POLL), async {
        assert!(read(&mut peer).await == POLL);
        peer.get_mut().write_all(&[0x81, 5, b'{']).await.unwrap();
        peer.get_mut().shutdown().await.unwrap();
    });
    assert!(matches!(result, Err(Error::LinkClosed)));
    closed(&mut link, &mut peer).await;
}

#[tokio::test]
async fn rejects_a_server_that_negotiates_an_unrequested_extension() {
    let listener = listener().await;
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (result, mut peer) = tokio::join!(Link::connect(&origin), async {
        let (socket, _) = listener.accept().await.unwrap();
        accept_hdr_async(socket, |_: &Request, mut response: Response| {
            response.headers_mut().insert(
                "Sec-WebSocket-Extensions",
                "permessage-deflate".parse().unwrap(),
            );
            Ok(response)
        })
        .await
        .unwrap()
    });
    assert!(matches!(result, Err(Error::LinkProtocol)));
    assert!(matches!(peer.next().await, Some(Err(_)) | None));
}
