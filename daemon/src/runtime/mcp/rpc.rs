use std::{future, io, sync::atomic::Ordering, time::Duration};

use akaito_protocol::{ErrorCode, MAX_FRAME_BYTES, MAX_TOOL_BYTES, Server};
use serde_json::{Value, json};
use tokio::{
    io::{
        AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
        BufReader,
    },
    sync::{mpsc::error::TrySendError, oneshot},
    time::{Instant, timeout, timeout_at},
};
use uuid::Uuid;

use super::{IO_TIMEOUT, Session, ToolCall, tools};
use crate::runtime::privacy;

pub(super) const PROTOCOL: &str = "2025-11-25";
pub(super) const MAX_REQUEST: usize = MAX_TOOL_BYTES + 4096;

type Reply = Result<String, ErrorCode>;

#[derive(PartialEq)]
enum Stage {
    New,
    Negotiated,
    Ready,
}

struct Pending {
    id: Value,
    deadline: Instant,
    reply: oneshot::Receiver<Reply>,
}

pub(super) async fn read_line(
    stream: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    limit: usize,
) -> io::Result<()> {
    // read_until is cancellation safe. A simultaneous tool reply can
    // interrupt a partial read, so account for bytes already in the buffer.
    stream
        .take((limit + 1 - line.len()) as u64)
        .read_until(b'\n', line)
        .await?;
    if line.pop() != Some(b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub(super) async fn write_line(
    stream: &mut (impl AsyncWrite + Unpin),
    packet: &[u8],
) -> io::Result<()> {
    timeout(IO_TIMEOUT, async {
        stream.write_all(packet).await?;
        stream.write_all(b"\n").await?;
        stream.flush().await
    })
    .await?
}

async fn authenticate<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    secret: &str,
) -> io::Result<()> {
    let mut presented = [0; 64];
    stream.read_exact(&mut presented).await?;
    let difference = presented
        .iter()
        .zip(secret.as_bytes())
        .fold(0u8, |diff, (left, right)| diff | (left ^ right));
    if secret.len() != presented.len() || difference != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    stream.write_all(&[1]).await
}

pub(super) async fn serve(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    session: &Session,
    call_timeout: Duration,
) -> io::Result<()> {
    timeout(IO_TIMEOUT, authenticate(&mut stream, &session.secret)).await??;
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let mut stage = Stage::New;
    let mut deadline = Instant::now() + Duration::from_secs(30);
    let mut line = Vec::new();
    let mut pending = None;
    loop {
        let response = tokio::select! {
            biased;
            (id, reply) = completion(&mut pending) => {
                if matches!(reply, Err(ErrorCode::Revoked)) {
                    session.revoked.store(true, Ordering::Relaxed);
                }
                Some(tool_response(&id, reply))
            }
            result = timeout_at(deadline, read_line(&mut reader, &mut line, MAX_REQUEST)) => {
                result??;
                if session.revoked.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let response = request(&line, session, &mut stage, &mut pending, call_timeout);
                line.clear();
                if stage == Stage::Ready {
                    deadline = Instant::now() + Duration::from_secs(3600);
                }
                response
            }
        };
        if let Some(response) = response {
            let packet = super::json::encode(&response, MAX_FRAME_BYTES).or_else(|_| {
                serde_json::to_vec(&tool_response(&response["id"], Err(ErrorCode::TooLarge)))
            })?;
            write_line(&mut write, &packet).await?;
        }
        if session.revoked.load(Ordering::Relaxed) {
            return Ok(());
        }
    }
}

async fn completion(pending: &mut Option<Pending>) -> (Value, Reply) {
    let Some(call) = pending else {
        return future::pending().await;
    };
    let result = match timeout_at(call.deadline, &mut call.reply).await {
        Ok(Ok(reply)) => reply,
        // A lost response or a timeout does not prove that the operation
        // was rejected. Reserve busy for calls known to be unsent.
        Ok(Err(_)) | Err(_) => Err(ErrorCode::Internal),
    };
    (pending.take().unwrap().id, result)
}

fn success(id: &Value, result: Value) -> Value {
    let mut response = json!({"jsonrpc":"2.0","id":id});
    response["result"] = result;
    response
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn tool_response(id: &Value, reply: Reply) -> Value {
    let checked = reply.and_then(|json| {
        let response = Server::ToolReply { json };
        response.validate().map_err(ErrorCode::from)?;
        let Server::ToolReply { json } = response else {
            unreachable!()
        };
        Ok(json)
    });
    let is_error = checked.is_err();
    let text = checked.unwrap_or_else(|code| json!({"code":code}).to_string());
    let mut result = json!({"isError":is_error, "content":[{"type":"text"}]});
    result["content"][0]["text"] = Value::String(text);
    success(id, result)
}

fn only(object: &Value, fields: &[&str]) -> bool {
    object
        .as_object()
        .is_some_and(|map| map.keys().all(|key| fields.contains(&key.as_str())))
}

fn params_only(params: &Value, fields: &[&str]) -> bool {
    params.as_object().is_some_and(|map| {
        map.iter().all(|(key, value)| {
            fields.contains(&key.as_str()) || (key == "_meta" && value.is_object())
        })
    })
}

fn initialized(params: &Value, id: &Value) -> Option<Value> {
    if !params_only(params, &["protocolVersion", "capabilities", "clientInfo"])
        || !params["capabilities"].is_object()
        || !["name", "version"].iter().all(|key| {
            params["clientInfo"][key]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        })
    {
        return None;
    }
    let version = match params["protocolVersion"].as_str()? {
        "" => return None,
        supported @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | PROTOCOL) => supported,
        _ => PROTOCOL,
    };
    Some(success(
        id,
        json!({
            "protocolVersion":version, "capabilities":{"tools":{"listChanged":false}},
            "serverInfo":{"name":"akaito","version":env!("CARGO_PKG_VERSION")}
        }),
    ))
}

fn request(
    line: &[u8],
    session: &Session,
    stage: &mut Stage,
    pending: &mut Option<Pending>,
    call_timeout: Duration,
) -> Option<Value> {
    let invalid = || error(&Value::Null, -32600, "invalid_request");
    let request = match super::json::decode(line) {
        Ok(value) => value,
        Err(e) if e.is_data() => return Some(invalid()),
        Err(_) => return Some(error(&Value::Null, -32700, "parse_error")),
    };
    let Some(method) = request["method"].as_str() else {
        return Some(invalid());
    };
    if !only(&request, &["jsonrpc", "id", "method", "params"]) || request["jsonrpc"] != "2.0" {
        return Some(invalid());
    }
    let empty = json!({});
    let params = request.get("params").unwrap_or(&empty);
    let Some(id) = request.get("id") else {
        // Notifications can acknowledge initialization or cancel a pending
        // response. In particular a tools/call notification has no effect.
        match method {
            "notifications/initialized"
                if *stage == Stage::Negotiated && params_only(params, &[]) =>
            {
                *stage = Stage::Ready;
            }
            "notifications/cancelled"
                if params_only(params, &["requestId", "reason"])
                    && pending
                        .as_ref()
                        .is_some_and(|call| params["requestId"] == call.id) =>
            {
                *pending = None;
            }
            _ => {}
        }
        return None;
    };
    if !(id.is_i64() || id.is_u64() || id.as_str().is_some_and(|s| s.len() <= 256))
        || pending.as_ref().is_some_and(|call| *id == call.id)
    {
        return Some(invalid());
    }
    let bad_params = || error(id, -32602, "invalid_params");
    match method {
        "ping" if params_only(params, &[]) => Some(success(id, json!({}))),
        "initialize" if *stage == Stage::New => {
            let response = initialized(params, id);
            if response.is_some() {
                *stage = Stage::Negotiated;
            }
            Some(response.unwrap_or_else(bad_params))
        }
        "initialize" | "notifications/initialized" => Some(error(id, -32600, "invalid_request")),
        _ if *stage != Stage::Ready => Some(error(id, -32002, "not_initialized")),
        "tools/list" if params_only(params, &[]) => Some(success(id, tools::list(session))),
        "tools/call" if params_only(params, &["name", "arguments"]) => {
            let payload = match tools::payload(session, params, line) {
                Ok(payload) => payload,
                Err(code) => {
                    let mut response = bad_params();
                    response["error"]["data"] = json!({"code":code});
                    return Some(response);
                }
            };
            // Keep the original tool arguments byte-for-byte or reject
            // locally. Do not post a redacted action on the agent's behalf.
            if ["body", "title"].iter().any(|key| {
                params["arguments"][key]
                    .as_str()
                    .is_some_and(|text| !privacy::safe(text))
            }) {
                let mut response = error(
                    id,
                    -32602,
                    "Remove credentials and hidden characters and use relative paths, then retry. 인증 정보와 숨은 문자를 제거하고 상대 경로를 사용해 다시 시도하세요.",
                );
                response["error"]["data"] = json!({"code":ErrorCode::InvalidInput});
                return Some(response);
            }
            if pending.is_some() {
                return Some(tool_response(id, Err(ErrorCode::Busy)));
            }
            let (reply, receiver) = oneshot::channel();
            let call = ToolCall {
                run_id: session.run_id,
                request_id: Uuid::new_v4(),
                payload,
                reply,
            };
            match session.calls.try_send(call) {
                Ok(()) => {
                    *pending = Some(Pending {
                        id: id.clone(),
                        deadline: Instant::now() + call_timeout,
                        reply: receiver,
                    });
                    None
                }
                Err(TrySendError::Full(_)) => Some(tool_response(id, Err(ErrorCode::Busy))),
                Err(TrySendError::Closed(_)) => {
                    Some(tool_response(id, Err(ErrorCode::Unauthorized)))
                }
            }
        }
        "ping" | "tools/list" | "tools/call" => Some(bad_params()),
        _ => Some(error(id, -32601, "method_not_found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akaito_protocol::Role;
    use tokio::{io::duplex, sync::mpsc};

    #[tokio::test]
    async fn timeout_releases_the_waiter_and_preserves_a_fragmented_following_packet() {
        let (calls, mut receiver) = mpsc::channel(1);
        let session = Session {
            secret: "a".repeat(64),
            role: Role::Coordinator,
            run_id: Uuid::new_v4(),
            issue_id: None,
            calls,
            revoked: false.into(),
        };
        let (server, client) = duplex(2048);
        let mut client = BufReader::new(client);
        let task = tokio::spawn(async move {
            let _ = serve(server, &session, Duration::from_millis(30)).await;
        });
        let dispatch = async {
            client.get_mut().write_all(&[b'a'; 64]).await.unwrap();
            assert_eq!(client.read_u8().await.unwrap(), 1);
            client.get_mut().write_all(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"client","version":"1"},"capabilities":{}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_issues"}}
{"jsonrpc":"2.0","id":3,"method":"pi"#).await.unwrap();
            let mut line = String::new();
            client.read_line(&mut line).await.unwrap();
            assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["id"], 1);
            let pending = receiver.recv().await.unwrap();
            line.clear();
            client.read_line(&mut line).await.unwrap();
            assert!(line.contains("internal"));
            assert!(pending.reply.is_closed());
            client.get_mut().write_all(b"ng\"}\n").await.unwrap();
            line.clear();
            client.read_line(&mut line).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap(),
                json!({"jsonrpc":"2.0","id":3,"result":{}})
            );
            drop(client);
            task.await.unwrap();
        };
        timeout(Duration::from_secs(3), dispatch).await.unwrap();
    }
}
