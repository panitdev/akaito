-- SQLx wraps this migration in one transaction. Keep the original names
-- for all inbound references (including the delivery view). Reinstall
-- cursor guards only after copying the existing acknowledged cursors.
PRAGMA defer_foreign_keys = ON;
CREATE TEMP TABLE saved_run AS SELECT seq, workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id, repository_id, worktree_id, initiated_by, parent_run_id, origin_message_id, status, credential_hash, native_stop_reason, created_at, started_at, ended_at, event_cursor FROM run;
DROP TABLE run;
CREATE TEMP TABLE saved_runtime_session AS SELECT workspace_id, id, department_id, issue_id, actor_id, conversation_id, repository_id, daemon_id, runtime, native_ref FROM runtime_session;
DROP TABLE runtime_session;

CREATE TABLE runtime_session (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    issue_id TEXT CHECK (issue_id <> ''),
    actor_id TEXT NOT NULL,
    conversation_id TEXT NOT NULL,
    repository_id TEXT,
    daemon_id TEXT,
    runtime TEXT NOT NULL CHECK (runtime IN ('fake', 'codex', 'opencode', 'builtin')),
    native_ref TEXT,
    issue_key TEXT AS (coalesce(issue_id, '')),
    builtin INTEGER AS (runtime = 'builtin'),
    CHECK ((daemon_id IS NULL) = builtin AND (repository_id IS NULL) = builtin),
    CHECK (NOT builtin OR (issue_id IS NULL AND native_ref IS NULL)),
    UNIQUE (workspace_id, id, department_id, issue_key, actor_id, builtin),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, conversation_id, actor_id, repository_id, runtime),
    UNIQUE (workspace_id, id, department_id, issue_key, actor_id, daemon_id, repository_id),
    FOREIGN KEY (workspace_id, department_id, actor_id, issue_key)
        REFERENCES actor (workspace_id, department_id, id, issue_key),
    FOREIGN KEY (workspace_id, department_id, conversation_id, issue_key)
        REFERENCES conversation (workspace_id, department_id, id, issue_key),
    FOREIGN KEY (workspace_id, repository_id, daemon_id)
        REFERENCES repository (workspace_id, id, daemon_id)
) STRICT;
INSERT INTO runtime_session (workspace_id, id, department_id, issue_id, actor_id, conversation_id, repository_id, daemon_id, runtime, native_ref) SELECT * FROM saved_runtime_session;
DROP TABLE saved_runtime_session;

CREATE TABLE run (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL CHECK (id <> ''),
    department_id TEXT NOT NULL,
    issue_id TEXT,
    actor_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    daemon_id TEXT,
    repository_id TEXT,
    worktree_id TEXT,
    initiated_by TEXT NOT NULL,
    parent_run_id TEXT,
    origin_message_id TEXT,
    status TEXT NOT NULL CHECK (status IN ('queued', 'starting', 'running', 'waiting_approval',
        'canceling', 'succeeded', 'failed', 'canceled', 'interrupted', 'unknown')),
    credential_hash BLOB UNIQUE CHECK (credential_hash IS NULL OR (length(credential_hash) = 32
        AND status IN ('queued', 'starting', 'running', 'waiting_approval', 'canceling'))),
    native_stop_reason TEXT,
    created_at INTEGER NOT NULL,
    started_at INTEGER,
    ended_at INTEGER,
    issue_key TEXT AS (coalesce(issue_id, '')),
    coordinator_config TEXT,
    coordinator_run_id TEXT AS (CASE WHEN issue_id IS NULL THEN id END),
    event_cursor INTEGER NOT NULL DEFAULT 0 CHECK (event_cursor >= 0),
    builtin INTEGER AS (daemon_id IS NULL),
    CHECK ((repository_id IS NULL) = builtin AND (NOT builtin OR issue_id IS NULL)),
    FOREIGN KEY (workspace_id, session_id, department_id, issue_key, actor_id, builtin)
        REFERENCES runtime_session (workspace_id, id, department_id, issue_key, actor_id, builtin),
    CHECK ((issue_id IS NULL) = (worktree_id IS NULL)),
    CHECK (issue_id IS NOT NULL OR parent_run_id IS NULL),
    UNIQUE (workspace_id, id),
    UNIQUE (workspace_id, id, actor_id),
    UNIQUE (workspace_id, id, daemon_id),
    UNIQUE (workspace_id, id, issue_id),
    UNIQUE (workspace_id, department_id, coordinator_run_id),
    FOREIGN KEY (workspace_id, session_id, department_id, issue_key, actor_id, daemon_id, repository_id)
        REFERENCES runtime_session (workspace_id, id, department_id, issue_key, actor_id, daemon_id, repository_id),
    FOREIGN KEY (workspace_id, worktree_id, issue_id, repository_id)
        REFERENCES worktree (workspace_id, id, issue_id, repository_id),
    FOREIGN KEY (workspace_id, initiated_by) REFERENCES workspace (workspace_id, owner_actor_id),
    FOREIGN KEY (workspace_id, department_id, parent_run_id)
        REFERENCES run (workspace_id, department_id, coordinator_run_id),
    FOREIGN KEY (workspace_id, origin_message_id) REFERENCES message (workspace_id, id)
) STRICT;
INSERT INTO run (seq, workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id, repository_id, worktree_id, initiated_by, parent_run_id, origin_message_id, status, credential_hash, native_stop_reason, created_at, started_at, ended_at, event_cursor) SELECT * FROM saved_run;
DROP TABLE saved_run;

CREATE UNIQUE INDEX active_session ON run (workspace_id, session_id)
    WHERE status IN ('queued', 'starting', 'running', 'waiting_approval', 'canceling', 'unknown');

CREATE UNIQUE INDEX active_writer ON run (workspace_id, worktree_id)
    WHERE status IN ('queued', 'starting', 'running', 'waiting_approval', 'canceling', 'unknown');

CREATE INDEX department_runs ON run (workspace_id, department_id, status, created_at, seq);

CREATE INDEX session_attempts ON run (workspace_id, session_id, seq);

CREATE INDEX issue_attempts ON run (workspace_id, issue_id, seq);

CREATE INDEX start_queue ON run (workspace_id, daemon_id) WHERE status = 'queued';

CREATE INDEX busy_issues ON run (workspace_id, department_id)
    WHERE issue_id IS NOT NULL
      AND (status IN ('starting', 'running', 'waiting_approval', 'unknown')
           OR (status = 'canceling' AND started_at IS NOT NULL));

CREATE TRIGGER run_cursor_initial BEFORE INSERT ON run
WHEN NEW.event_cursor IS NOT 0
BEGIN
    SELECT RAISE(ABORT, 'invalid_initial_event_cursor');
END;

CREATE TRIGGER run_cursor_contiguous BEFORE UPDATE OF event_cursor ON run
WHEN NEW.event_cursor IS NOT OLD.event_cursor
    AND (NEW.event_cursor IS NOT OLD.event_cursor + 1
         OR NOT EXISTS (SELECT 1 FROM run_event WHERE workspace_id = NEW.workspace_id
                        AND run_id = NEW.id AND seq = NEW.event_cursor))
BEGIN
    SELECT RAISE(ABORT, 'noncontiguous_event_cursor');
END;

CREATE TRIGGER run_cursor_no_delete BEFORE DELETE ON run
WHEN OLD.event_cursor > 0
BEGIN
    SELECT RAISE(ABORT, 'event_cursor_deletion_forbidden');
END;

CREATE INDEX machine_run ON run (workspace_id, daemon_id, status, id);

CREATE UNIQUE INDEX active_home ON run (workspace_id, department_id)
    WHERE issue_id IS NULL
      AND status IN ('queued','starting','running','waiting_approval','canceling','unknown');

CREATE TRIGGER run_delivery_insert AFTER INSERT ON run
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND delivery_run_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER run_delivery_update AFTER UPDATE OF workspace_id, id, session_id ON run
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND delivery_run_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER session_delivery_insert AFTER INSERT ON runtime_session
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND session_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER session_delivery_update
AFTER UPDATE OF workspace_id, id, conversation_id ON runtime_session
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND session_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE UNIQUE INDEX builtin_home ON runtime_session (workspace_id, conversation_id)
    WHERE builtin;
CREATE INDEX builtin_queue ON run (status, seq) WHERE builtin AND ended_at IS NULL;

ALTER TABLE department ADD COLUMN coordinator_config TEXT CHECK (
    coordinator_config IS NULL OR (json_valid(coordinator_config)
    AND json_extract(coordinator_config, '$.provider') IN ('openai', 'anthropic')
    AND json_type(coordinator_config, '$.model') = 'text'));

CREATE TABLE provider_key (
    workspace_id TEXT NOT NULL REFERENCES workspace (workspace_id),
    provider TEXT NOT NULL CHECK (provider IN ('openai','anthropic')),
    nonce BLOB NOT NULL CHECK (length(nonce) = 12),
    ciphertext BLOB NOT NULL,
    PRIMARY KEY (workspace_id, provider)
) STRICT;

ALTER TABLE daemon ADD COLUMN connected_at INTEGER;
ALTER TABLE daemon ADD COLUMN disconnected_at INTEGER;
CREATE TRIGGER link_changed AFTER UPDATE OF connection_id ON daemon
WHEN NEW.connection_id IS NOT OLD.connection_id
BEGIN
    UPDATE daemon SET disconnected_at = CASE WHEN NEW.connection_id IS NULL THEN CAST(unixepoch('subsec')*1000 AS INTEGER) END,
        connected_at = CASE WHEN NEW.connection_id IS NOT NULL THEN NEW.last_seen_at END
    WHERE workspace_id = NEW.workspace_id AND id = NEW.id;
END;

CREATE TABLE wakeup (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    daemon_id TEXT NOT NULL,
    source_run_id TEXT NOT NULL,
    request_id TEXT NOT NULL,
    note TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    outcome TEXT CHECK (outcome IN ('fired','replaced','expired','canceled','revoked','switched')),
    ended_at INTEGER,
    run_id TEXT,
    CHECK ((ended_at IS NULL) = (outcome IS NULL)),
    CHECK ((outcome IS 'fired') = (run_id IS NOT NULL)),
    UNIQUE (workspace_id, source_run_id, request_id),
    FOREIGN KEY (workspace_id, daemon_id) REFERENCES daemon (workspace_id, id),
    FOREIGN KEY (workspace_id, department_id, source_run_id)
        REFERENCES run (workspace_id, department_id, coordinator_run_id),
    FOREIGN KEY (workspace_id, department_id, run_id)
        REFERENCES run (workspace_id, department_id, coordinator_run_id)
) STRICT;
CREATE UNIQUE INDEX pending_wakeup ON wakeup (workspace_id, department_id) WHERE outcome IS NULL;
CREATE INDEX wakeup_history ON wakeup (workspace_id, department_id, seq);

CREATE TRIGGER revoke_wakeup AFTER UPDATE OF revoked_at ON daemon
WHEN NEW.revoked_at IS NOT NULL
BEGIN
    UPDATE wakeup SET outcome = CASE WHEN expires_at <= NEW.revoked_at THEN 'expired' ELSE 'revoked' END,
        ended_at = min(expires_at, NEW.revoked_at)
    WHERE workspace_id = NEW.workspace_id AND daemon_id = NEW.id AND outcome IS NULL;
END;

-- Deferred counters include references to the dropped originals. Check
-- the final graph explicitly before clearing those transient violations.
CREATE TEMP TABLE fk_check (violations INTEGER CHECK (violations = 0));
INSERT INTO fk_check SELECT count(*) FROM pragma_foreign_key_check;
DROP TABLE fk_check;
PRAGMA defer_foreign_keys = OFF;
