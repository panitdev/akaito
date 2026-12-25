use std::{path::Path, process::Stdio, time::Duration};

use tokio::{io::AsyncReadExt, process::Command, time::timeout};

use crate::{Error, Result};

const MAX_OUTPUT: u64 = 64 * 1024;

/// kill_on_drop covers the direct child. A worktree add can have children
/// of its own. Kill its private process group on cancellation or timeout,
/// while the unreaped leader still owns the PID. After wait, id() is None.
struct GitProcess(tokio::process::Child);

#[cfg(unix)]
impl Drop for GitProcess {
    fn drop(&mut self) {
        use rustix::process::{Pid, Signal, kill_process_group};
        if let Some(pid) = self.0.id().and_then(|id| Pid::from_raw(id as i32)) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
    }
}

/// Fixed executable, arguments and configuration. Never inherit discovery
/// overrides, command configuration, tracing, credentials or a user PATH.
pub(super) async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new("/usr/bin/git");
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    for setting in [
        "core.hooksPath=/dev/null",
        "core.fsmonitor=false",
        "core.attributesFile=/dev/null",
        "core.excludesFile=/dev/null",
        "submodule.recurse=false",
        "fetch.recurseSubmodules=false",
        "protocol.allow=never",
        "maintenance.auto=false",
        "gc.auto=0",
        "worktree.guessRemote=false",
        "worktree.useRelativePaths=false",
        "branch.autoSetupMerge=false",
        "checkout.workers=1",
    ] {
        command.args(["-c", setting]);
    }
    let mut process = GitProcess(command.args(args).spawn().map_err(|_| Error::Repository)?);
    let read = async {
        let child = &mut process.0;
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .ok_or(Error::Repository)?
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut output)
            .await?;
        if output.len() as u64 > MAX_OUTPUT || !child.wait().await?.success() {
            return Err(Error::Repository);
        }
        String::from_utf8(output).map_err(|_| Error::Repository)
    };
    timeout(Duration::from_secs(60), read)
        .await
        .map_err(|_| Error::Repository)?
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    use std::fs;
    use tokio::time::sleep;

    #[tokio::test]
    async fn dropping_a_pending_command_stops_the_git_descendant_before_release() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("test-results");
        fs::create_dir_all(&base).unwrap();
        let fixture = tempfile::tempdir_in(base).unwrap();
        let dir = fixture.path();
        git(dir, &["init", "--quiet", "--initial-branch=main"])
            .await
            .unwrap();

        // A command-only fixture alias makes Git wait on a descendant.
        // Bound the descendant's lifetime even if the test is interrupted.
        const ARGS: &[&str] = &[
            "-c",
            "alias.wait-for-test=!echo started > started; i=0; \
            while test ! -f release && test $i -lt 100; do sleep 0.02; i=$((i+1)); done; \
            if test -f release; then echo late > late; fi",
            "wait-for-test",
        ];
        let mut pending = Box::pin(git(dir, ARGS));
        tokio::select! {
            _ = async {
                while !dir.join("started").exists() {
                    sleep(Duration::from_millis(10)).await;
                }
            } => (),
            result = &mut pending => panic!("fixture exited early: {result:?}"),
            _ = sleep(Duration::from_secs(5)) => panic!("fixture did not start"),
        }
        drop(pending);
        fs::write(dir.join("release"), "resume").unwrap();
        sleep(Duration::from_millis(250)).await;
        assert!(!dir.join("late").exists());
    }
}
