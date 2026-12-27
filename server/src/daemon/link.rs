//! One outstanding request and reply per machine. No read-ahead or job queue.
//! Never log frames, upgrade headers, URLs or underlying transport errors.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use akaito_protocol::{Client, ErrorCode as Code, LINK_PATH, MAX_FRAME_BYTES, Server};
use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, Uri, Version, header},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::SinkExt;
use sqlx::SqlitePool;
use tokio::{
    sync::{Mutex as AsyncMutex, Semaphore},
    time::{Instant, timeout, timeout_at},
};

use super::{Connection, events, machines, queue};
use crate::product::{ErrorCode, dispatch, scope::RunCredential};

const MAX_LINKS: usize = 64;
const MAX_PAIR_ATTEMPTS: usize = 20;
const AUTH: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(30);
#[cfg(not(test))]
const WRITE: Duration = Duration::from_secs(5);
#[cfg(test)]
const WRITE: Duration = Duration::from_millis(250);
const OPERATION: Duration = Duration::from_secs(10);

struct Links {
    _instance: std::fs::File,
    // SQLite admits one writer. Give links FIFO turns instead of racing
    // busy timeouts. Browser requests use the same pool independently.
    database: AsyncMutex<SqlitePool>,
    slots: Arc<Semaphore>,
    attempts: Mutex<VecDeque<Instant>>,
}

pub(crate) fn routes(pool: SqlitePool, instance: std::fs::File) -> Router {
    Router::new()
        .route(LINK_PATH, get(upgrade))
        .with_state(Arc::new(Links {
            _instance: instance,
            database: AsyncMutex::new(pool),
            slots: Arc::new(Semaphore::new(MAX_LINKS)),
            attempts: Mutex::new(VecDeque::new()),
        }))
}

// Axum verifies Upgrade and Version values, but accepts a substring of
// Connection and any Sec-WebSocket-Key. Require a single upgrade and a
// canonical base64 nonce of exactly 16 bytes (four unused bits are zero).
fn valid_handshake(headers: &HeaderMap) -> bool {
    let single = |name| {
        let mut values = headers.get_all(name).iter();
        let value = values.next()?.as_bytes();
        values.next().is_none().then_some(value)
    };
    let Some(key) = single(header::SEC_WEBSOCKET_KEY) else {
        return false;
    };
    key.len() == 24
        && key[..21]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        && matches!(key[21], b'A' | b'Q' | b'g' | b'w')
        && key[22..] == *b"=="
        && single(header::HOST).is_some()
        && single(header::UPGRADE).is_some()
        && single(header::SEC_WEBSOCKET_VERSION).is_some()
        && single(header::CONNECTION).is_some_and(|value| {
            let mut upgrade = false;
            for token in value.split(|&b| b == b',').map(<[u8]>::trim_ascii) {
                if token.eq_ignore_ascii_case(b"upgrade") && !upgrade {
                    upgrade = true;
                } else if !token.eq_ignore_ascii_case(b"keep-alive") {
                    return false;
                }
            }
            upgrade
        })
        && !headers.contains_key(header::TRANSFER_ENCODING)
        && (!headers.contains_key(header::CONTENT_LENGTH)
            || single(header::CONTENT_LENGTH) == Some(b"0".as_slice()))
        && !headers.contains_key(header::SEC_WEBSOCKET_PROTOCOL)
        && !headers.contains_key(header::SEC_WEBSOCKET_EXTENSIONS)
}

async fn upgrade(
    State(links): State<Arc<Links>>,
    uri: Uri,
    version: Version,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    // same_origin already checked the public authority. This endpoint
    // accepts no browser context, even from our own trusted origin.
    if headers.contains_key(header::ORIGIN)
        || headers.contains_key(header::COOKIE)
        || headers.contains_key(header::AUTHORIZATION)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(ws) = ws else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if version != Version::HTTP_11 || uri.query().is_some() || !valid_handshake(&headers) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Ok(slot) = links.slots.clone().try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    ws.max_frame_size(MAX_FRAME_BYTES)
        .max_message_size(MAX_FRAME_BYTES)
        .read_buffer_size(16 * 1024)
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_FRAME_BYTES + 14)
        .on_upgrade(move |mut socket| async move {
            let _slot = slot;
            if let Some(link) = authenticate(&mut socket, &links).await {
                // Session drops the socket on any failed write or flush. A
                // subsequent Close could otherwise resume the buffered frame.
                let drained = session(socket, &links, link).await;
                // A replaced socket must never clear its successor's presence.
                let _ = timeout(OPERATION, async {
                    let pool = links.database.lock().await;
                    machines::disconnect(&pool, link).await
                })
                .await;
                if let Some(mut socket) = drained {
                    let _ = timeout(WRITE, socket.close()).await;
                }
            }
        })
}

async fn send(socket: &mut WebSocket, response: Server) -> Option<()> {
    // The outer JSON escaping can put even a bounded tool reply over 8 MiB.
    let text = response
        .encode()
        .or_else(|error| Server::Error { code: error.into() }.encode())
        .ok()?;
    timeout(WRITE, socket.send(Message::Text(text.into())))
        .await
        .ok()?
        .ok()
}

async fn final_reply(socket: &mut WebSocket, response: Server) {
    if send(socket, response).await.is_some() {
        let _ = timeout(WRITE, socket.close()).await;
    }
}

async fn receive(socket: &mut WebSocket, limit: Duration) -> Option<Client> {
    // A trickle of partial messages or control frames never resets the deadline.
    let deadline = Instant::now() + limit;
    let mut controls = 0;
    let code = loop {
        let Ok(Some(Ok(frame))) = timeout_at(deadline, socket.recv()).await else {
            return None;
        };
        match frame {
            Message::Text(text) => match Client::decode(&text) {
                Ok(message) => return Some(message),
                Err(error) => break error.into(),
            },
            Message::Binary(_) => break Code::InvalidInput,
            Message::Ping(_) | Message::Pong(_) => {
                controls += 1;
                if controls > 8 {
                    break Code::Busy;
                }
                // Tungstenite has already queued the Pong for a Ping.
                timeout_at(deadline, socket.flush()).await.ok()?.ok()?;
            }
            Message::Close(_) => {
                let _ = timeout_at(deadline, socket.flush()).await;
                return None;
            }
        }
    };
    final_reply(socket, Server::Error { code }).await;
    None
}

// One bounded rolling minute per instance. No trust in client IP headers,
// and neither unbounded per-address state nor storage of guessed codes.
fn reserve_attempt(links: &Links) -> bool {
    let Ok(mut attempts) = links.attempts.lock() else {
        return false;
    };
    let now = Instant::now();
    while attempts
        .front()
        .is_some_and(|start| now.duration_since(*start) >= Duration::from_secs(60))
    {
        attempts.pop_front();
    }
    if attempts.len() == MAX_PAIR_ATTEMPTS {
        return false;
    }
    attempts.push_back(now);
    true
}

async fn authenticate(socket: &mut WebSocket, links: &Links) -> Option<Connection> {
    let response = match receive(socket, AUTH).await? {
        Client::Pair { code, name } => {
            if reserve_attempt(links) {
                timeout(OPERATION, async {
                    let pool = links.database.lock().await;
                    machines::pair(&pool, &code, &name).await
                })
                .await
                .ok()?
                .unwrap_or_else(|error| Server::Error { code: error.into() })
            } else {
                Server::Error { code: Code::Busy }
            }
        }
        Client::Login { token, runtimes } => {
            match timeout(OPERATION, async {
                let pool = links.database.lock().await;
                machines::login(&pool, &token, &runtimes).await
            })
            .await
            .ok()?
            {
                Ok(link) => return Some(link),
                Err(error) => Server::Error { code: error.into() },
            }
        }
        _ => Server::Error {
            code: Code::Unauthorized,
        },
    };
    final_reply(socket, response).await;
    None
}

async fn session(mut socket: WebSocket, links: &Links, link: Connection) -> Option<WebSocket> {
    let welcome = Server::Welcome {
        workspace_id: link.workspace_id,
        daemon_id: link.daemon_id,
    };
    send(&mut socket, welcome).await?;

    let mut first = true;
    let mut next = None;
    loop {
        let request = receive(&mut socket, IDLE).await?;
        let allowed = match &request {
            Client::Sync { after, .. } => *after == next,
            Client::Login { .. } | Client::Pair { .. } => false,
            Client::Poll { .. } => !first && next.is_none(),
            // Lost and replay may follow each server page.
            _ => !first,
        };
        let response = timeout(OPERATION, async {
            let pool = links.database.lock().await;
            let result = if allowed {
                dispatch_request(&pool, link, request).await
            } else {
                Err(ErrorCode::InvalidInput)
            };
            // The service checks authority in the transaction that used it.
            // Check again before replying, including tool decode failures,
            // replays and denials. A waiting run may itself be unauthorized.
            match machines::touch(&pool, link).await {
                Ok(()) => Some(result.unwrap_or_else(|error| Server::Error { code: error.into() })),
                Err(ErrorCode::Unauthorized) => Some(Server::Error {
                    code: Code::Revoked,
                }),
                // An effect may have committed. Drop the reply for reconciliation
                // instead of reporting a definitive failure or forwarding data.
                Err(_) => None,
            }
        })
        .await
        .ok()??;
        // Extra local batches use after=None and ignore the repeated first page.
        if let Server::Synced { next: cursor, .. } = &response
            && (first || next.is_some())
        {
            first = false;
            next = *cursor;
        }
        let revoked = matches!(
            response,
            Server::Error {
                code: Code::Revoked
            }
        );
        send(&mut socket, response).await?;
        if revoked || !allowed {
            return Some(socket);
        }
    }
}

async fn dispatch_request(
    pool: &SqlitePool,
    link: Connection,
    request: Client,
) -> Result<Server, ErrorCode> {
    match request {
        Client::Pair { .. } | Client::Login { .. } => return Err(ErrorCode::InvalidInput),
        Client::Register {
            repository_id,
            name,
            default_branch,
        } => {
            machines::register(pool, link, repository_id, &name, default_branch.as_deref()).await?;
        }
        Client::Sync { local, after } => return queue::sync(pool, link, &local, after).await,
        Client::Lost { run_id } => queue::lost(pool, link, run_id).await?,
        Client::Poll {
            can_start,
            can_steer,
        } => {
            return queue::poll(pool, link, can_start, &can_steer).await;
        }
        Client::StartAck {
            command_id,
            run_id,
            secret,
        } => {
            return queue::start_ack(pool, link, command_id, run_id, &secret).await;
        }
        Client::StopAck { command_id, run_id } => {
            queue::stop_ack(pool, link, command_id, run_id).await?;
        }
        Client::InputAck { run_id, message_id } => {
            queue::input_ack(pool, link, run_id, message_id).await?;
        }
        Client::ResponseAck {
            run_id,
            approval_id,
            allowed,
        } => {
            events::response_ack(pool, link, run_id, approval_id, allowed).await?;
        }
        Client::Tool {
            run_id,
            secret,
            request_id,
            payload,
        } => {
            let credential = RunCredential::on_link(link, run_id, secret.0);
            let reply = dispatch::agent(pool, &credential, request_id, payload.as_bytes()).await?;
            let json = serde_json::to_string(&reply).map_err(|_| ErrorCode::Internal)?;
            return Ok(Server::ToolReply { json });
        }
        Client::Event { run_id, seq, event } => {
            return events::event(pool, link, run_id, seq, &event).await;
        }
    }
    Ok(Server::Ack {})
}

#[cfg(test)]
mod tests;
