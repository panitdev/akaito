//! The test is the only listener between the driver and its real server.
//! Dropping the relay cuts both sockets without a close handshake.
use super::{Client, Code, Job, Server, Socket};
use akaito_daemon::link::Link;
use akaito_protocol::{LocalCursor, MAX_FRAME_BYTES, RemoteCursor};
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tokio_tungstenite::{
    accept_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};
use uuid::Uuid;

pub(super) fn ack(run_id: Uuid, cursor: i64, turn_continues: bool) -> Server {
    Server::EventAck {
        run_id,
        cursor,
        turn_continues,
    }
}

// One request at a time. Never log a frame or an underlying socket error.
pub(super) struct Relay {
    daemon: Socket,
    server: Link,
}

impl Relay {
    pub(super) async fn accept(
        listener: &TcpListener,
        addr: SocketAddr,
    ) -> (Self, Vec<LocalCursor>, Vec<RemoteCursor>) {
        let (tcp, _) = listener.accept().await.unwrap();
        let config = WebSocketConfig::default()
            .max_frame_size(Some(MAX_FRAME_BYTES))
            .max_message_size(Some(MAX_FRAME_BYTES))
            .write_buffer_size(0)
            .max_write_buffer_size(MAX_FRAME_BYTES + 14);
        let daemon = accept_async_with_config(tcp, Some(config))
            .await
            .unwrap_or_else(|_| panic!("relay upgrade failed"));
        let server = Link::connect(&format!("http://{addr}")).await.unwrap();
        let mut relay = Self { daemon, server };
        let login = relay.read().await;
        assert!(matches!(login, Client::Login { .. }));
        assert!(matches!(
            relay.forward(&login).await,
            Server::Welcome { .. }
        ));
        let sync = relay.read().await;
        let reply = relay.forward(&sync).await;
        let (Client::Sync { local, after: None }, Server::Synced { runs, next: None }) =
            (sync, reply)
        else {
            panic!("expected a fresh cursor exchange");
        };
        let register = relay.read().await;
        assert!(matches!(register, Client::Register { .. }));
        assert!(relay.forward(&register).await == Server::Ack {});
        (relay, local, runs)
    }

    pub(super) async fn read(&mut self) -> Client {
        let Some(Ok(Message::Text(text))) = self.daemon.next().await else {
            panic!("missing daemon request");
        };
        Client::decode(&text).unwrap()
    }

    // A cut after ask() loses the reply to an already committed request.
    pub(super) async fn ask(&mut self, frame: &Client) -> Server {
        self.server.request(frame).await.unwrap()
    }

    pub(super) async fn reject(&mut self, frame: &Client, code: Code) {
        assert!(self.ask(frame).await == Server::Error { code });
    }

    pub(super) async fn forward(&mut self, frame: &Client) -> Server {
        let reply = self.ask(frame).await;
        assert!(
            self.daemon
                .send(Message::text(reply.encode().unwrap()))
                .await
                .is_ok()
        );
        reply
    }

    pub(super) async fn start(&mut self, run: Uuid) -> (Server, Client) {
        let poll = self.read().await;
        assert!(matches!(
            poll,
            Client::Poll {
                can_start: true,
                ..
            }
        ));
        let reply = self.forward(&poll).await;
        let Server::Work {
            job: Job::Start(job),
        } = &reply
        else {
            panic!("missing start");
        };
        let ack = self.read().await;
        assert!(job.run_id == run);
        assert!(matches!(ack, Client::StartAck { run_id, command_id, .. }
            if run_id == run && command_id == job.command_id));
        (reply, ack)
    }

    // Poll frequency and the relative timing of progress and MCP calls can
    // vary. Pass ordinary traffic through until the chosen cut point.
    async fn until(&mut self, stop: impl Fn(&Client) -> bool) -> Client {
        loop {
            let frame = self.read().await;
            if stop(&frame) {
                return frame;
            }
            match &frame {
                Client::Poll { .. } => assert!(matches!(
                    self.forward(&frame).await,
                    Server::Work {
                        job: Job::Idle {} | Job::Respond { .. } | Job::Input { .. }
                    }
                )),
                Client::Event { run_id, seq, .. } => {
                    assert!(self.forward(&frame).await == ack(*run_id, *seq, false));
                }
                _ => panic!("unexpected request before cut point"),
            }
        }
    }

    pub(super) async fn next(&mut self) -> Client {
        self.until(|frame| !matches!(frame, Client::Poll { .. }))
            .await
    }

    pub(super) async fn event(&mut self, seq: i64) -> Client {
        self.until(|frame| matches!(frame, Client::Event { seq: n, .. } if *n == seq))
            .await
    }

    pub(super) async fn tool(&mut self) -> Client {
        self.until(|frame| matches!(frame, Client::Tool { .. }))
            .await
    }
}
