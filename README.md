# Akaito

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/brand/wordmark-dark.svg">
  <img src="design/brand/wordmark.svg" alt="" width="240">
</picture>

[한국어](README.ko.md)

Chat with a department’s coordinator while named workers handle coding
issues in Git worktrees on your machine. Each issue records who did what.
Try it first with a simulation that needs no model account.

## Install the CLI

The `akaito` CLI runs on the machine where agents work. Releases support
x86-64 and ARM64 Linux.

```bash
curl -fsSL https://github.com/panitdev/akaito/releases/latest/download/install.sh | sh
```

The script checks the download and installs a native package with `apt` or
`pacman`, using `sudo`. On other distributions it puts a static binary in
`~/.local/bin` and expects Git at `/usr/bin/git`. Run it again to upgrade.

To install by hand, download a package from the
[latest release](https://github.com/panitdev/akaito/releases/latest).

```bash
sudo apt install ./akaito_*_amd64.deb            # Debian, Ubuntu
sudo pacman -U ./akaito-*-x86_64.pkg.tar.zst     # Arch
```

The server is built from source, as described next.

## Build from a clean clone

Start both Bash terminals at the project root as a regular Linux user.
Install a C compiler and linker, Rust with Cargo (edition 2024), Git at
`/usr/bin/git`, Bun and Node.js. The Linux x86-64 reference setup used Rust
1.101.0 nightly, Git 2.56.1, Bun 1.4.3 and Node 26.15.1. Minimum versions
and other platforms are unverified.

```bash
(cd web && bun install --frozen-lockfile && bun run build) &&
  cargo build --workspace --locked
```

The examples use `web/dist` and Cargo’s default `target/debug`. SQLite
databases and migrations are automatic.

Choose a short absolute temporary path outside Git repositories, without
symlinks. To use another location, set `TMPDIR` in both terminals. Save the
printed paths for restarts. The OS may clear temporary files, so use
private persistent directories for real work.

## Start the server in terminal 1

Generate a private sign-in pepper from at least 32 random bytes.
Do this once per instance and reuse the secret on every restart.

```bash
set +x
umask 077
state=$(mktemp -d "${TMPDIR:-/tmp}/ak.XXXXXXXX") &&
  node -e '
    const secret = require("node:crypto").randomBytes(32).toString("hex")
    require("node:fs").writeFileSync(process.argv[1], secret, { flag: "wx", mode: 0o600 })
  ' "$state/pepper" &&
  printf 'state=%s\n' "$state"
```

Leave this running. To restart, restore `state` and repeat only this block.
Keep `app.db` and `auth.db` outside the web build.

```bash
set +x
umask 077
AKAITO_BIND=127.0.0.1:3210 \
AKAITO_ORIGIN=http://localhost:3210 \
AKAITO_WEB_DIR="$PWD/web/dist" \
AKAITO_DATA_DIR="${state:?}/server" \
AKAITO_PEPPER="$(<"$state/pepper")" \
  ./target/debug/akaito-server
```

1. Open [http://localhost:3210](http://localhost:3210) exactly. The server
   checks host and origin. Allow cookies.
2. Select **Create account**, enter a username like `mina`, choose **Continue**,
   set a unique password and select **Create account**. This signs you in.
   Use the same username and password next time.
3. Name your workspace `Studio`. Select **Create workspace**, **Open workspace**
   and **Generate code**. Only the latest code works, once within ten minutes.

## Optional server coordinator

Departments use the machine by default. For a coordinator that can answer
while the machine is offline, set `AKAITO_SECRET_KEY` on the server to 32
random bytes encoded as 64 hex digits. Keep it separate from the sign-in
pepper and reuse it on restart. Back up the database before upgrading.

The [server coordinator API](docs/server-coordinator.md) lets the owner
save an OpenAI or Anthropic key and select a model per department. Chat
and issue data can go to that provider at the owner's expense. Workers
still run on the machine. In department settings, under **Coordinator**, choose
**Run on server**, select a provider, save your key and pick or enter a model ID.
Use **Manage API keys** there to replace or delete workspace keys.

## Pair and run in terminal 2

Use a private terminal. Enter just the code at the prompt. The following Bash
command keeps the code out of shell history and process arguments.

```bash
set +x
umask 077
unset AKAITO_CODEX_BIN AKAITO_FAKE_SCRIPT
machine=$(mktemp -d "${TMPDIR:-/tmp}/ak-local.XXXXXXXX") &&
  printf 'machine=%s\n' "$machine"
daemon="$PWD/target/debug/akaito"
export AKAITO_DAEMON_DIR="${machine:?}/daemon"
(
  read -rsp 'Code? ' code && printf '\n' &&
    printf '%s\n' "$code" | AKAITO_SERVER=http://localhost:3210 "$daemon" pair --stdin
)
```

After **Machine paired**, create a disposable repository with one commit.
Register it at the Git root, then leave the daemon running.

```bash
mkdir "${machine:?}/demo" &&
  (
    cd "$machine/demo" &&
      git init --initial-branch=main --template= . &&
      printf 'Hello\n' > hello.txt &&
      git add hello.txt &&
      git -c user.name=Demo -c user.email=demo@example.invalid commit -m "Initial example" &&
      "$daemon" repo add .
  ) &&
  "$daemon" run
```

To restart, restore `machine`, `daemon` and `AKAITO_DAEMON_DIR` and use
`"$daemon" run`. Each private directory pairs with one workspace. Protect
`daemon.db` and backups containing the credential. Revoke access under
**Machines**. See the [daemon guide](docs/daemon.md).

## Try an issue

1. Wait for **Online** and **Registered**. Choose **Create**, name the
   department `Backend`, select `demo` and **Simulation**, then **Create department**.
2. Send a chat message. The default simulation replies without opening
   issues, requesting approval, executing commands or editing files.
   The server still records messages and the daemon creates real worktrees.
3. Select **New issue** (under **Issues** on a phone), enter a title,
   choose **Create issue** and then **Start**. Expand the worker’s run.
   Look for the result and a linked notice in chat.
4. **Stop** requests cancellation. Wait for confirmation. **Continue**
   keeps the worker and worktree. **Start fresh** changes the worker and
   keeps the files. The UI flags lost session history.

For a longer demo with approvals, load the [example JSON](docs/fake.md)
via `AKAITO_FAKE_SCRIPT` at daemon startup in a fresh test workspace.
Scripted tools **really create issues and change workspace data**.

## Native apps

Use the account, workspace and department you set up above. Enter the same
server origin and sign in with your username and password. Chat, issues
and approval decisions are shared with the web app. The standalone daemon
must be running on the machine that hosts the repository.

### GPUI desktop

Akaito saves the session for that exact server in the Linux Secret Service
(GNOME Keyring or KWallet). It never saves your password. On startup it
checks the session with the server and reopens your last workspace. The
session lasts until the server’s cookie expires, normally seven days.
If secure storage is locked or unavailable, a notice lets you know that
closing the app will sign you out.

If the server is unreachable, choose **Try again** to keep the session.
**Sign out** clears it locally even offline. Revoking it on the server
requires a connection. On a shared computer, sign out before closing.

On Linux, use a graphical session with GPU drivers, Fontconfig, FreeType,
XKB and the Wayland or X11 libraries. From the checkout root run

```bash
cargo build --release --locked -j 4 --manifest-path desktop/Cargo.toml
"${CARGO_TARGET_DIR:-desktop/target}/release/akaito-desktop"
```

To set up another machine, open **Machines**. Paste the output of
`realpath target/debug/akaito` into the CLI field. **Install CLI** copies
the local binary to `~/.local/bin/akaito` without replacing existing files.
Choose **Generate code** and **Pair this machine**, then enter the absolute
path to a trusted checkout, **Register repository** and **Start daemon**.
The CLI respects `AKAITO_DAEMON_DIR`. Skip setup for an already running
daemon.

The app reads GNOME's animation preference at launch. Use **Reduce motion**
in the app on other desktops.

The desktop uses Charlotte GPUI with Labs. The first build needs Git and
access to the pinned GitHub revision. Open the workspace menu for language,
theme and motion settings. Enter sends and Shift+Enter adds a line.
With Fcitx5 Hangul on X11, one Enter can commit the final syllable and
send the complete message once. The unread count includes replies only.
When you return, the start of the conversation may flash before the saved
reading position appears.
See [desktop acceptance](PROGRESS.md#desktop-acceptance).

### Jetpack Compose for Android

Set `JAVA_HOME` to JDK 21 and `ANDROID_HOME` to an Android SDK with platform
36.1 and Build Tools 36.1.0. The project includes its Gradle wrapper.

```bash
(cd android && ./gradlew assembleDebug)
```

Install `android/build/outputs/apk/debug/akaito-debug.apk` on the phone.
Use an HTTPS server reachable from the phone. Loopback addresses on the
phone refer to the phone itself.

For an APK to keep and update, sign `assembleRelease` with your own key,
alias `akaito`: set `AKAITO_ANDROID_KEYSTORE` to its path and
`AKAITO_ANDROID_KEYSTORE_PASSWORD`. Keep the key safe. Android accepts an
update only if it has the same signature.

### Verify native clients

Build the server, web app and CLI first as above. Run these from the root
one at a time. Each live test gets its own server, account, Git repository
and scripted fake daemon. The fixture checks the actor on the chat, issue,
approval and both attempts after the client exits.

```bash
cargo test --manifest-path desktop/Cargo.toml --locked
scripts/native-flow cargo run --manifest-path desktop/Cargo.toml --locked --example native_flow
(cd android && ./gradlew lintDebug testDebugUnitTest)
scripts/native-flow android/gradlew -p android testDebugUnitTest --tests dev.akaito.LiveTest
```

## Opt in to Codex

**Departments provide no security isolation.** Agents run as the daemon’s
OS user and may read files and use logins available to that user.

When idle, stop the daemon with Ctrl+C. In terminal 2, enable a trusted
Codex CLI for this launch. Its path must be absolute. Codex uses its
existing login and may consume model usage.

```bash
codex_bin=$(command -v codex) && AKAITO_CODEX_BIN="$codex_bin" "$daemon" run
```

Choose **Codex** in **Department settings** and save. A coordinator can
open and start issues independently. In **Needs you** or the thread,
review each command, file or tool request and choose **Allow once** or
**Deny**. Unanswered requests expire as denied. Approvals cover only
what the runtime asks about. Codex uses its workspace-write sandbox.
The [app-server adapter](docs/codex.md) was checked with 0.180.0. The
protocol reserves `opencode`. There is no OpenCode adapter.

## Operating limits

- An instance supports multiple accounts. Each v1 workspace has one owner.
  Workspaces isolate server data. Choose a trusted server, which receives
  your prompts, progress and results.
- Register only trusted repositories. Review the retained work in
  `$AKAITO_DAEMON_DIR/worktrees/`. Locate each checkout with
  `git -C "$machine/demo" worktree list`.
  Preserve uncommitted edits and unmerged branches. Akaito never
  automatically deletes, pushes or merges this work.
- Offline or revoked machines may still be working. Check the machine.
  Akaito never automatically restarts or reassigns an `interrupted` or
  `unknown` run. Continue interrupted work manually. An unknown run
  retains its session and worktree.
- Self-hosting uses the same single server process per instance. For remote
  access, terminate TLS at a trusted proxy, set `AKAITO_ORIGIN` and pairing
  `AKAITO_SERVER` to the same public HTTPS origin without a path, preserve
  the public `Host` and forward WebSocket upgrades for
  [`/daemon/v1/link`](docs/protocol.md). Keep the backend private. The daemon
  connects outbound. The public origin allows HTTP only on loopback.
- Embedded Pyratite is the default, with open registration. To use an existing
  Pyratite server, set both `AKAITO_PYRATITE_URL` (an HTTP or HTTPS base URL,
  e.g. `http://surge:3000`) and `AKAITO_PYRATITE_TOKEN` (a private service token
  with `introspect` and `browser_proxy` grants). Omit userinfo, query and fragment
  from the URL. That server manages accounts and registration. Akaito ignores
  `AKAITO_PEPPER` and leaves `auth.db` untouched. Switching modes does not carry
  over workspaces because the identity IDs differ.
- Sign-in limits count attempts per address. If only the proxy can reach the
  server, set `AKAITO_TRUST_PROXY=1` so that they use the last address in
  `X-Forwarded-For`. Otherwise all visitors share one limit.
- `docker build .` makes an image with the server and the web app. It listens
  on port 3210 and keeps its data in `/data`. Set `AKAITO_ORIGIN`. For
  embedded auth, set `AKAITO_PEPPER` and back it up with `/data`. Losing the
  pepper prevents sign-in.

## Verify

Stop the server before rebuilding. Install rustfmt and Clippy. Run
Chromium with its sandbox enabled. Playwright uses
`PLAYWRIGHT_CHROMIUM_EXECUTABLE`, then `/usr/bin/chromium`, then its own
installed browser. Allow Unix sockets and loopback ports including 4176
(override with `AKAITO_TEST_PORT`).

```bash
scratch=$(mktemp -d "${TMPDIR:-/tmp}/ak-test.XXXXXXXX") &&
  TMPDIR="$scratch" ./scripts/check
```

This checks formatting, lint, builds, Rust tests and browser tests including
local server and daemon integration. It uses simulated runtimes. The
[real Codex check](docs/codex.md#m5-proof) is separate and requires a
disposable repository, an existing login and manual approval decisions.

## License

[Apache-2.0](LICENSE)
