//! One outstanding request per outbound daemon connection.

use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use akaito_protocol::{Client, LINK_PATH, MAX_FRAME_BYTES, Server};
use futures_util::{FutureExt, SinkExt, StreamExt};
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, client_async_tls_with_config,
    tungstenite::{Error as WsError, Message, error::ProtocolError, protocol::WebSocketConfig},
};
use url::{Host, Url};

use crate::{Error, Result, server_origin};

#[cfg(not(test))]
const TIME_LIMIT: Duration = Duration::from_secs(15);
#[cfg(test)]
const TIME_LIMIT: Duration = Duration::from_millis(500);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

// The socket buffers can contain credentials. Never derive Debug.
pub struct Link {
    socket: Option<Socket>,
}

impl Link {
    pub async fn connect(origin: &str) -> Result<Self> {
        let socket = timeout(TIME_LIMIT, open(server_origin(origin)?))
            .await
            .map_err(|_| Error::LinkTimeout)??;
        Ok(Self {
            socket: Some(socket),
        })
    }

    /// Only a complete exchange leaves the socket reusable. Taking ownership
    /// before the first await also disconnects if the caller cancels this future.
    /// The caller decides how to reconcile after a disconnect. Never retry here.
    pub async fn request(&mut self, message: &Client) -> Result<Server> {
        let mut socket = self.socket.take().ok_or(Error::LinkClosed)?;
        let reply = timeout(TIME_LIMIT, async {
            let result = exchange(&mut socket, message).await;
            if matches!(result, Err(Error::LinkProtocol)) {
                let _ = socket.close(None).await;
            }
            result
        })
        .await
        .map_err(|_| Error::LinkTimeout)??;
        if !matches!(message, Client::Pair { .. }) {
            self.socket = Some(socket);
        }
        Ok(reply)
    }
}

async fn open(mut url: Url) -> Result<Socket> {
    let tls = url.scheme() == "https";
    let port = url.port_or_known_default().ok_or(Error::InvalidOrigin)?;
    let stream = match url.host().ok_or(Error::InvalidOrigin)? {
        // Keep the original Host header, but never send localhost through DNS.
        Host::Domain("localhost") => {
            let local = [
                SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
            ];
            TcpStream::connect(local.as_slice()).await
        }
        Host::Ipv4(ip) => TcpStream::connect((ip, port)).await,
        Host::Ipv6(ip) => TcpStream::connect((ip, port)).await,
        Host::Domain(host) if tls => TcpStream::connect((host, port)).await,
        _ => return Err(Error::InvalidOrigin),
    }
    .map_err(|_| Error::LinkClosed)?;
    let peer = stream.peer_addr().map_err(|_| Error::LinkClosed)?;
    if !tls && !peer.ip().is_loopback() {
        return Err(Error::InvalidOrigin);
    }

    url.set_scheme(if tls { "wss" } else { "ws" })
        .map_err(|_| Error::InvalidOrigin)?;
    url.set_path(LINK_PATH);
    let config = WebSocketConfig::default()
        .max_frame_size(Some(MAX_FRAME_BYTES))
        .max_message_size(Some(MAX_FRAME_BYTES))
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_FRAME_BYTES + 14); // One masked frame, including header.
    // A single upgrade on this socket. The default TLS connector uses rustls
    // and WebPKI roots. Do not follow redirects or forward browser state.
    let (socket, response) = client_async_tls_with_config(url.as_str(), stream, Some(config), None)
        .await
        .map_err(|_| Error::LinkClosed)?;
    if response.headers().contains_key("Sec-WebSocket-Extensions") {
        return Err(Error::LinkProtocol);
    }
    Ok(socket)
}

async fn exchange(socket: &mut Socket, request: &Client) -> Result<Server> {
    let text = request.encode().map_err(|_| Error::InvalidData)?;
    // No unsolicited work. Reject an already-buffered reply before sending
    // another request, even when both replies would have the same type.
    if let Some(queued) = receive(socket).now_or_never() {
        queued?;
        return Err(Error::LinkProtocol);
    }
    socket
        .send(Message::text(text))
        .await
        .map_err(|_| Error::LinkClosed)?;
    let reply = receive(socket).await?;
    if !expected(request, &reply) {
        return Err(Error::LinkProtocol);
    }
    Ok(reply)
}

async fn receive(socket: &mut Socket) -> Result<Server> {
    while let Some(frame) = socket.next().await {
        match frame {
            Ok(Message::Text(text)) => {
                return Server::decode(&text).map_err(|_| Error::LinkProtocol);
            }
            // Tungstenite queues replies to Ping and Close automatically.
            Ok(Message::Ping(_)) => socket.flush().await.map_err(|_| Error::LinkClosed)?,
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) => {
                let _ = socket.flush().await;
                return Err(Error::LinkClosed);
            }
            Err(
                WsError::Io(_)
                | WsError::ConnectionClosed
                | WsError::AlreadyClosed
                | WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake),
            ) => break,
            _ => return Err(Error::LinkProtocol),
        }
    }
    Err(Error::LinkClosed)
}

fn expected(request: &Client, reply: &Server) -> bool {
    if matches!(reply, Server::Error { .. }) {
        return true;
    }
    match request {
        Client::Pair { .. } => matches!(reply, Server::Paired { .. }),
        Client::Login { .. } => matches!(reply, Server::Welcome { .. }),
        Client::Sync { .. } => matches!(reply, Server::Synced { .. }),
        Client::Poll { .. } => matches!(reply, Server::Work { .. }),
        Client::StartAck { run_id, .. } => {
            matches!(reply, Server::Launch { run_id: id, .. } if id == run_id)
        }
        Client::Event { run_id, .. } => {
            matches!(reply, Server::EventAck { run_id: id, .. } if id == run_id)
        }
        Client::Tool { .. } => matches!(reply, Server::ToolReply { .. }),
        Client::Register { .. }
        | Client::Lost { .. }
        | Client::StopAck { .. }
        | Client::InputAck { .. }
        | Client::ResponseAck { .. } => matches!(reply, Server::Ack {}),
    }
}

#[cfg(test)]
#[tokio::test]
async fn stalled_upgrade_and_incomplete_reply_time_out_and_discard_the_socket() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (link, mut peer) = tokio::join!(Link::connect(&origin), async {
        let (stream, _) = listener.accept().await.unwrap();
        tokio_tungstenite::accept_async(stream).await.unwrap()
    });
    let mut link = link.unwrap();
    let poll = Client::Poll {
        can_start: false,
        can_steer: vec![],
    };

    // Stall a second upgrade and leave the first link mid-frame. Keep both
    // peers open until the client gives up so neither failure can be EOF.
    timeout(Duration::from_secs(5), async {
        let (upgrade, reply, _, ()) = tokio::join!(
            Link::connect(&origin),
            link.request(&poll),
            async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut method = [0; 4];
                stream.read_exact(&mut method).await.unwrap();
                assert_eq!(&method, b"GET ");
                stream
            },
            async {
                assert!(matches!(peer.next().await, Some(Ok(Message::Text(_)))));
                peer.get_mut().write_all(&[0x81, 5, b'{']).await.unwrap();
            }
        );
        assert!(matches!(upgrade, Err(Error::LinkTimeout)));
        assert!(matches!(reply, Err(Error::LinkTimeout)));
        assert!(matches!(link.request(&poll).await, Err(Error::LinkClosed)));
        assert_eq!(peer.get_mut().read(&mut [0]).await.unwrap(), 0);
    })
    .await
    .unwrap();
}
