//! One bounded, newline-delimited app-server stream per run.
use std::{env, path::Path, process::Stdio, time::Duration};

use akaito_protocol::MAX_FRAME_BYTES;
use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

use super::{Error, LOST, OPERATION, mcp};

pub(super) struct Process(Child);

impl Process {
    pub fn spawn(executable: &Path, cwd: &Path) -> Result<(Self, Pipe), Error> {
        let mut command = Command::new(executable);
        command
            .args(["app-server", "--stdio"])
            .current_dir(cwd)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true);
        for feature in ["apps", "plugins", "hooks", "multi_agent"] {
            command.args(["--disable", feature]);
        }
        // Let the installed CLI use its own login. In particular no auth
        // variables, daemon settings, relay capability or shell startup flags.
        for key in [
            "HOME",
            "PATH",
            "SHELL",
            "USER",
            "LOGNAME",
            "LANG",
            "LC_CTYPE",
            "LC_ALL",
            "TZ",
            "TMPDIR",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "XDG_RUNTIME_DIR",
            "XDG_STATE_HOME",
            "CODEX_HOME",
        ] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
        let mut process = Self(command.spawn().map_err(|_| Error::Unavailable)?);
        let pipe = Pipe {
            input: process.0.stdin.take().ok_or(Error::Unavailable)?,
            output: BufReader::new(process.0.stdout.take().ok_or(Error::Unavailable)?),
            partial: Vec::new(),
        };
        Ok((process, pipe))
    }

    // The unreaped child still owns its PID. Never signal a group after
    // wait, and never use a successful wait as evidence about a native turn.
    pub fn stop(&mut self) {
        if let Some(pid) = self.0.id().and_then(|id| Pid::from_raw(id as i32)) {
            let _ = kill_process_group(pid, Signal::KILL);
            let _ = self.0.start_kill();
        }
    }

    pub async fn reap(mut self) -> Result<(), Error> {
        self.stop();
        timeout(Duration::from_millis(750), self.0.wait())
            .await
            .map_err(|_| LOST)?
            .map_err(|_| LOST)?;
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) struct Pipe {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    partial: Vec<u8>,
}

pub(super) enum Submission {
    Incoming(Value),
    Written(bool),
}

impl Pipe {
    /// Native IDs are bounded ASCII. Keep either decision within POSIX
    /// PIPE_BUF. A pending write has sent no bytes, so it can safely lose
    /// to an incoming withdrawal, a changed patch, or the end of a turn.
    pub async fn submit(
        &mut self,
        grant: Option<Value>,
        denial: Value,
        context: &super::Context,
        expires_at: i64,
    ) -> Result<Submission, Error> {
        use std::{future::poll_fn, pin::Pin, task::Poll};
        use tokio::io::AsyncWrite;
        fn packet(message: Value) -> Result<Vec<u8>, Error> {
            let mut bytes = mcp::json::encode(&message, 511).map_err(|_| LOST)?;
            bytes.push(b'\n');
            Ok(bytes)
        }
        let grant = grant.map(packet).transpose()?;
        let denial = packet(denial)?;
        let write = poll_fn(|cx| {
            // Serialize only a nonblocking write attempt with Stop.
            let fenced = context.fenced.lock().unwrap();
            let current = grant
                .as_ref()
                .filter(|_| !*fenced && crate::now_ms() < expires_at);
            let bytes = current.unwrap_or(&denial);
            match Pin::new(&mut self.input).poll_write(cx, bytes) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(Ok(n)) if n == bytes.len() => {
                    Poll::Ready(Ok(Submission::Written(current.is_some())))
                }
                Poll::Ready(_) => Poll::Ready(Err(LOST)),
            }
        });
        // Once even a prefix has arrived, finish that frame first. The
        // command deadline bounds an incomplete line. Otherwise a split
        // withdrawal could be mistaken for confirmation of our write.
        if self.partial.is_empty() {
            tokio::select! {
                biased;
                ready = self.output.fill_buf() => { ready.map_err(|_| LOST)?; }
                result = write => return result,
            }
        }
        Ok(Submission::Incoming(self.read().await?.0))
    }

    pub async fn write(&mut self, message: Value) -> Result<(), Error> {
        let mut packet = mcp::json::encode(&message, MAX_FRAME_BYTES).map_err(|_| LOST)?;
        packet.push(b'\n');
        timeout(OPERATION, self.input.write_all(&packet))
            .await
            .map_err(|_| LOST)?
            .map_err(|_| LOST)
    }

    pub async fn read(&mut self) -> Result<(Value, usize), Error> {
        // A command can win select! halfway through a line. read_until
        // retains those bytes in partial even when the future is dropped.
        (&mut self.output)
            .take((MAX_FRAME_BYTES + 1 - self.partial.len()) as u64)
            .read_until(b'\n', &mut self.partial)
            .await
            .map_err(|_| LOST)?;
        if self.partial.pop() != Some(b'\n') {
            return Err(LOST);
        }
        let size = self.partial.len();
        let frame = mcp::json::decode_with_limit(&self.partial, 32_768).map_err(|_| LOST)?;
        self.partial.clear();
        // Codex stdio omits the jsonrpc marker. A frame must have exactly
        // one discriminator. Never interpret a malformed reply as a refusal.
        if !frame.is_object()
            || frame.get("jsonrpc").is_some_and(|v| v != "2.0")
            || ["method", "result", "error"]
                .iter()
                .filter(|k| frame.get(**k).is_some())
                .count()
                != 1
            || frame
                .get("method")
                .is_some_and(|v| v.as_str().is_none_or(str::is_empty))
            || (frame.get("method").is_none() && frame.get("params").is_some())
        {
            return Err(LOST);
        }
        Ok((frame, size))
    }
}

#[cfg(test)]
mod tests;
