use std::{
    env,
    fs::File,
    io,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::{FileTypeExt, MetadataExt},
    },
    path::Path,
};

use akaito_protocol::{ErrorCode, MAX_FRAME_BYTES};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{UnixStream, unix::pipe},
    time::timeout,
};

use super::{CALL_TIMEOUT, IO_TIMEOUT, json, private_directory, rpc};
use crate::{Error, Result, runtime::Mcp};

pub const SOCKET_ENV: &str = "AKAITO_MCP_SOCKET";
pub const SECRET_ENV: &str = "AKAITO_MCP_SECRET";

pub fn secret_hex(mcp: &Mcp) -> String {
    mcp.secret
        .0
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

async fn connect(path: &Path, secret: &str) -> Result<UnixStream> {
    if secret.len() != 64 || !secret.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::InvalidData);
    }
    private_directory(path.parent().ok_or(Error::UnsafeStorage)?)?;
    let meta = path.symlink_metadata()?;
    if !meta.file_type().is_socket()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7777 != 0o600
    {
        return Err(Error::UnsafeStorage);
    }
    timeout(IO_TIMEOUT, async {
        let mut socket = UnixStream::connect(path).await?;
        socket.write_all(secret.as_bytes()).await?;
        if socket.read_u8().await? != 1 {
            return Err(Error::InvalidData);
        }
        Ok(socket)
    })
    .await
    .map_err(|_| Error::Io)?
}

// Runtime processes use either anonymous pipes or Unix socket pairs.
fn socket(file: File) -> Result<UnixStream> {
    let stream = std::os::unix::net::UnixStream::from(OwnedFd::from(file));
    stream.set_nonblocking(true)?;
    Ok(UnixStream::from_std(stream)?)
}

/// Entry point for `akaito mcp`. No store, link or run credentials.
pub async fn relay_stdio() -> Result<()> {
    let path = env::var_os(SOCKET_ENV).ok_or(Error::InvalidData)?;
    let secret = env::var(SECRET_ENV).map_err(|_| Error::InvalidData)?;
    let mut stream = connect(Path::new(&path), &secret).await?;
    let input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let output = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let input: Box<dyn AsyncRead + Send + Unpin> = if input.metadata()?.file_type().is_socket() {
        Box::new(socket(input)?)
    } else {
        Box::new(pipe::Receiver::from_file(input)?)
    };
    let output: Box<dyn AsyncWrite + Send + Unpin> = if output.metadata()?.file_type().is_socket() {
        Box::new(socket(output)?)
    } else {
        Box::new(pipe::Sender::from_file(output)?)
    };
    // Never leave a blocking stdin reader behind when the server closes.
    let (read, write) = stream.split();
    tokio::select! {
        result = transfer(input, write) => result,
        result = transfer(read, output) => result,
    }
}

async fn transfer(
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<()> {
    let mut bytes = [0; 8192];
    loop {
        let n = input.read(&mut bytes).await?;
        if n == 0 {
            return Ok(());
        }
        timeout(IO_TIMEOUT, output.write_all(&bytes[..n]))
            .await
            .map_err(|_| Error::Io)??;
    }
}

async fn response(
    reader: &mut BufReader<UnixStream>,
    id: i64,
) -> std::result::Result<Value, ErrorCode> {
    let mut packet = Vec::new();
    rpc::read_line(reader, &mut packet, MAX_FRAME_BYTES)
        .await
        .map_err(|_| ErrorCode::Internal)?;
    let mut value = json::decode(&packet).map_err(|_| ErrorCode::Internal)?;
    if value["jsonrpc"] != "2.0" || value["id"] != id {
        return Err(ErrorCode::Internal);
    }
    if let Some(error) = value.get("error") {
        return Err(serde_json::from_value(error["data"]["code"].clone())
            .unwrap_or(ErrorCode::InvalidInput));
    }
    Ok(value["result"].take())
}

/// The fake connects as an MCP client, with the same handshake, filtering
/// and transport acknowledgements as an external runtime. No implicit retry.
pub async fn call(
    mcp: &Mcp,
    name: &str,
    arguments: Value,
) -> std::result::Result<Value, ErrorCode> {
    let mut request = json!({
        "jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name}
    });
    request["params"]["arguments"] = arguments;
    let packet = json::encode(&request, rpc::MAX_REQUEST).map_err(|_| ErrorCode::TooLarge)?;
    drop(request);
    let socket = connect(&mcp.socket, &secret_hex(mcp))
        .await
        .map_err(|_| ErrorCode::Unauthorized)?;
    let mut reader = BufReader::new(socket);
    timeout(CALL_TIMEOUT + IO_TIMEOUT, async {
        let init = json!({
            "jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":rpc::PROTOCOL,"capabilities":{},
                "clientInfo":{"name":"akaito-fake","version":env!("CARGO_PKG_VERSION")}
            }
        });
        rpc::write_line(reader.get_mut(), init.to_string().as_bytes())
            .await
            .map_err(|_| ErrorCode::Internal)?;
        let accepted = response(&mut reader, 1).await?;
        if accepted["protocolVersion"] != rpc::PROTOCOL
            || !accepted["capabilities"]["tools"].is_object()
        {
            return Err(ErrorCode::UnsupportedVersion);
        }
        for bytes in [
            br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.as_slice(),
            &packet,
        ] {
            rpc::write_line(reader.get_mut(), bytes)
                .await
                .map_err(|_| ErrorCode::Internal)?;
        }
        let result = response(&mut reader, 2).await?;
        let item = &result["content"][0];
        if item["type"] != "text" {
            return Err(ErrorCode::Internal);
        }
        let text = item["text"].as_str().ok_or(ErrorCode::Internal)?;
        // A full issue thread includes up to 50 messages with 64 mentions
        // each, plus attempts and activity. Count values while decoding.
        let value =
            json::decode_with_limit(text.as_bytes(), 32_768).map_err(|_| ErrorCode::Internal)?;
        match result["isError"].as_bool() {
            Some(false) if value.is_object() => Ok(value),
            Some(true) => {
                Err(serde_json::from_value(value["code"].clone()).unwrap_or(ErrorCode::Internal))
            }
            _ => Err(ErrorCode::Internal),
        }
    })
    .await
    .map_err(|_| ErrorCode::Internal)?
}
