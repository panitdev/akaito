-- SQLx wraps the migration in a transaction. Both references from workspace
-- to actor are deferred, so we can replace actor without disabling FK checks.
CREATE TEMP TABLE original_actor AS SELECT workspace_id, id, kind, name, name_key FROM actor;
DROP TABLE actor;

-- In v1 only the owner can initiate a chain of actions.
CREATE UNIQUE INDEX workspace_initiator ON workspace (workspace_id, owner_actor_id);

-- Machine identities only. Pairing and repository registration come in M2.
CREATE TABLE daemon (
    workspace_id TEXT NOT NULL REFERENCES workspace (workspace_id),
    id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) > 0),
    PRIMARY KEY (workspace_id, id)
) STRICT;

CREATE TABLE repository (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    daemon_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) > 0),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, daemon_id),
    FOREIGN KEY (workspace_id, daemon_id) REFERENCES daemon (workspace_id, id)
) STRICT;

-- Insert department first, then coordinator and home in the same transaction.
CREATE TABLE department (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) > 0),
    name_key TEXT NOT NULL CHECK (length(name_key) > 0),
    coordinator_id TEXT NOT NULL,
    home_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
    runtime TEXT NOT NULL CHECK (runtime IN ('fake', 'codex', 'opencode')),
    run_limit INTEGER NOT NULL DEFAULT 2 CHECK (run_limit > 0),
    created_at INTEGER NOT NULL,
    coordinator_kind TEXT AS ('coordinator'),
    home_kind TEXT AS ('home'),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, name_key),
    FOREIGN KEY (workspace_id, repository_id) REFERENCES repository (workspace_id, id),
    FOREIGN KEY (workspace_id, id, coordinator_id, coordinator_kind)
        REFERENCES actor (workspace_id, department_id, id, kind) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (workspace_id, id, home_id, home_kind)
        REFERENCES conversation (workspace_id, department_id, id, kind) DEFERRABLE INITIALLY DEFERRED
) STRICT;

-- A nullable field would bypass a composite FK in SQLite. The non-null
-- issue_key on actors, conversations, sessions and runs binds home to home
-- and a worker to its own issue. Empty issue IDs are forbidden.
CREATE TABLE actor (
    workspace_id TEXT NOT NULL REFERENCES workspace (workspace_id) ON DELETE RESTRICT,
    id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('human', 'system', 'coordinator', 'worker')),
    name TEXT NOT NULL CHECK (length(name) > 0),
    name_key TEXT NOT NULL CHECK (length(name_key) > 0),
    department_id TEXT,
    issue_id TEXT,
    name_overridden INTEGER NOT NULL DEFAULT 0 CHECK (name_overridden IN (0, 1)),
    retired_at INTEGER,
    issue_key TEXT AS (coalesce(issue_id, '')),
    is_agent INTEGER AS (kind IN ('coordinator', 'worker')),
    CHECK (is_agent = (department_id IS NOT NULL)),
    CHECK ((kind = 'worker') = (issue_id IS NOT NULL)),
    CHECK (kind = 'coordinator' OR name_overridden = 0),
    CHECK (kind = 'worker' OR retired_at IS NULL),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, kind),
    UNIQUE (workspace_id, id, is_agent),
    UNIQUE (workspace_id, department_id, id, kind),
    UNIQUE (workspace_id, department_id, id, issue_key),
    FOREIGN KEY (workspace_id, department_id) REFERENCES department (workspace_id, id),
    FOREIGN KEY (workspace_id, department_id, issue_id)
        REFERENCES issue (workspace_id, department_id, id)
) STRICT;

CREATE UNIQUE INDEX workspace_actor_kind ON actor (workspace_id, kind) WHERE department_id IS NULL;
CREATE UNIQUE INDEX department_coordinator ON actor (workspace_id, department_id) WHERE kind = 'coordinator';
CREATE UNIQUE INDEX department_actor_name ON actor (workspace_id, department_id, name_key);
CREATE UNIQUE INDEX current_worker ON actor (workspace_id, issue_id)
    WHERE kind = 'worker' AND retired_at IS NULL;

CREATE TRIGGER actor_identity_immutable
BEFORE UPDATE OF workspace_id, id, kind, department_id, issue_id ON actor
WHEN NEW.workspace_id <> OLD.workspace_id OR NEW.id <> OLD.id OR NEW.kind <> OLD.kind
    OR NEW.department_id IS NOT OLD.department_id OR NEW.issue_id IS NOT OLD.issue_id
BEGIN
    SELECT RAISE(ABORT, 'immutable_actor_identity');
END;

CREATE TRIGGER worker_identity_immutable
BEFORE UPDATE OF name, name_key, retired_at ON actor
WHEN OLD.kind = 'worker' AND (NEW.name <> OLD.name OR NEW.name_key <> OLD.name_key
    OR (OLD.retired_at IS NOT NULL AND NEW.retired_at IS NOT OLD.retired_at))
BEGIN
    SELECT RAISE(ABORT, 'immutable_worker_identity');
END;

CREATE TRIGGER actor_no_delete
BEFORE DELETE ON actor
BEGIN
    SELECT RAISE(ABORT, 'actor_deletion_forbidden');
END;

CREATE TABLE conversation (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('home', 'issue')),
    issue_id TEXT,
    issue_key TEXT AS (coalesce(issue_id, '')),
    CHECK ((kind = 'issue') = (issue_id IS NOT NULL)),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, issue_id),
    UNIQUE (workspace_id, department_id, id, kind),
    UNIQUE (workspace_id, department_id, id, issue_key),
    FOREIGN KEY (workspace_id, department_id) REFERENCES department (workspace_id, id),
    FOREIGN KEY (workspace_id, department_id, issue_id)
        REFERENCES issue (workspace_id, department_id, id) DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE UNIQUE INDEX department_home ON conversation (workspace_id, department_id) WHERE kind = 'home';

CREATE TABLE issue (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL CHECK (id <> ''),
    department_id TEXT NOT NULL,
    number INTEGER NOT NULL CHECK (number > 0),
    title TEXT NOT NULL CHECK (length(title) > 0),
    body TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open'
        CHECK (status IN ('open', 'in_progress', 'in_review', 'done', 'canceled')),
    opened_by TEXT NOT NULL,
    run_id TEXT,
    initiated_by TEXT NOT NULL,
    conversation_id TEXT NOT NULL,
    origin_message_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    opener_kind TEXT AS (CASE WHEN run_id IS NULL THEN 'human' ELSE 'coordinator' END),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, department_id, id),
    UNIQUE (workspace_id, department_id, number),
    FOREIGN KEY (workspace_id, department_id) REFERENCES department (workspace_id, id),
    FOREIGN KEY (workspace_id, opened_by, opener_kind) REFERENCES actor (workspace_id, id, kind),
    FOREIGN KEY (workspace_id, run_id, opened_by) REFERENCES run (workspace_id, id, actor_id),
    FOREIGN KEY (workspace_id, initiated_by) REFERENCES workspace (workspace_id, owner_actor_id),
    FOREIGN KEY (workspace_id, department_id, conversation_id, id)
        REFERENCES conversation (workspace_id, department_id, id, issue_key) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (workspace_id, origin_message_id) REFERENCES message (workspace_id, id)
) STRICT;

CREATE INDEX issues_by_run ON issue (workspace_id, run_id) WHERE run_id IS NOT NULL;

INSERT INTO actor (workspace_id, id, kind, name, name_key) SELECT * FROM original_actor;
DROP TABLE original_actor;

CREATE TABLE runtime_session (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    issue_id TEXT CHECK (issue_id <> ''),
    actor_id TEXT NOT NULL,
    conversation_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
    daemon_id TEXT NOT NULL,
    runtime TEXT NOT NULL CHECK (runtime IN ('fake', 'codex', 'opencode')),
    native_ref TEXT,
    issue_key TEXT AS (coalesce(issue_id, '')),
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

CREATE TABLE worktree (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    issue_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
    branch TEXT,
    base_revision TEXT,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, issue_id),
    UNIQUE (workspace_id, id, issue_id, repository_id),
    FOREIGN KEY (workspace_id, issue_id) REFERENCES issue (workspace_id, id),
    FOREIGN KEY (workspace_id, repository_id) REFERENCES repository (workspace_id, id)
) STRICT;

CREATE TRIGGER worktree_binding_immutable
BEFORE UPDATE OF workspace_id, id, issue_id, repository_id ON worktree
WHEN NEW.workspace_id <> OLD.workspace_id OR NEW.id <> OLD.id
    OR NEW.issue_id <> OLD.issue_id OR NEW.repository_id <> OLD.repository_id
BEGIN
    SELECT RAISE(ABORT, 'immutable_worktree_binding');
END;

-- seq gives ties on millisecond timestamps a durable insertion order.
CREATE TABLE run (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL CHECK (id <> ''),
    department_id TEXT NOT NULL,
    issue_id TEXT,
    actor_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    daemon_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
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
    coordinator_run_id TEXT AS (CASE WHEN issue_id IS NULL THEN id END),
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

-- Unknown ownership still reserves both the session and the checkout.
CREATE UNIQUE INDEX active_session ON run (workspace_id, session_id)
    WHERE status IN ('queued', 'starting', 'running', 'waiting_approval', 'canceling', 'unknown');
CREATE UNIQUE INDEX active_writer ON run (workspace_id, worktree_id)
    WHERE status IN ('queued', 'starting', 'running', 'waiting_approval', 'canceling', 'unknown');
CREATE INDEX department_runs ON run (workspace_id, department_id, status, created_at, seq);

CREATE TABLE message (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    conversation_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    run_id TEXT,
    initiated_by TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'comment' CHECK (kind IN ('comment', 'result', 'notice')),
    body TEXT NOT NULL,
    linked_issue_id TEXT,
    source_run_id TEXT,
    delivery TEXT NOT NULL DEFAULT 'none'
        CHECK (delivery IN ('none', 'prompt', 'queued', 'steer', 'delivered')),
    delivery_run_id TEXT,
    created_at INTEGER NOT NULL,
    is_agent INTEGER AS (run_id IS NOT NULL),
    CHECK (kind <> 'result' OR run_id IS NOT NULL),
    CHECK ((kind = 'notice') = (source_run_id IS NOT NULL)),
    CHECK ((kind = 'notice') = (linked_issue_id IS NOT NULL)),
    CHECK (delivery = 'none' OR actor_id = initiated_by),
    CHECK (delivery_run_id IS NULL OR delivery <> 'none'),
    UNIQUE (workspace_id, id),
    UNIQUE (workspace_id, source_run_id),
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversation (workspace_id, id),
    FOREIGN KEY (workspace_id, actor_id, is_agent) REFERENCES actor (workspace_id, id, is_agent),
    FOREIGN KEY (workspace_id, run_id, actor_id) REFERENCES run (workspace_id, id, actor_id),
    FOREIGN KEY (workspace_id, initiated_by) REFERENCES workspace (workspace_id, owner_actor_id),
    FOREIGN KEY (workspace_id, source_run_id, linked_issue_id) REFERENCES run (workspace_id, id, issue_id),
    FOREIGN KEY (workspace_id, delivery_run_id) REFERENCES run (workspace_id, id) DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE INDEX conversation_messages ON message (workspace_id, conversation_id, created_at, seq);
CREATE UNIQUE INDEX run_result ON message (workspace_id, run_id) WHERE kind = 'result';

CREATE TABLE message_mention (
    workspace_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    start INTEGER NOT NULL CHECK (start >= 0),
    end INTEGER NOT NULL CHECK (end > start),
    actor_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('department', 'coordinator', 'worker')),
    target_kind TEXT AS (CASE WHEN kind = 'department' THEN 'coordinator' ELSE kind END),
    PRIMARY KEY (workspace_id, message_id, start),
    FOREIGN KEY (workspace_id, message_id) REFERENCES message (workspace_id, id),
    FOREIGN KEY (workspace_id, actor_id, target_kind) REFERENCES actor (workspace_id, id, kind)
) STRICT;

CREATE TABLE activity (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    issue_id TEXT,
    actor_id TEXT NOT NULL,
    run_id TEXT,
    initiated_by TEXT NOT NULL,
    action TEXT NOT NULL CHECK (length(action) > 0),
    before TEXT,
    after TEXT,
    created_at INTEGER NOT NULL,
    is_agent INTEGER AS (run_id IS NOT NULL),
    UNIQUE (workspace_id, id),
    FOREIGN KEY (workspace_id, department_id) REFERENCES department (workspace_id, id),
    FOREIGN KEY (workspace_id, department_id, issue_id) REFERENCES issue (workspace_id, department_id, id),
    FOREIGN KEY (workspace_id, actor_id, is_agent) REFERENCES actor (workspace_id, id, is_agent),
    FOREIGN KEY (workspace_id, run_id, actor_id) REFERENCES run (workspace_id, id, actor_id),
    FOREIGN KEY (workspace_id, initiated_by) REFERENCES workspace (workspace_id, owner_actor_id)
) STRICT;

CREATE INDEX issue_activity ON activity (workspace_id, issue_id, created_at, seq);

CREATE TRIGGER activity_no_update BEFORE UPDATE ON activity
BEGIN
    SELECT RAISE(ABORT, 'activity_is_append_only');
END;

CREATE TRIGGER activity_no_delete BEFORE DELETE ON activity
BEGIN
    SELECT RAISE(ABORT, 'activity_is_append_only');
END;

CREATE TABLE command (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    daemon_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('start', 'stop')),
    created_at INTEGER NOT NULL,
    UNIQUE (workspace_id, id),
    UNIQUE (workspace_id, run_id, kind),
    FOREIGN KEY (workspace_id, run_id, daemon_id) REFERENCES run (workspace_id, id, daemon_id)
) STRICT;

CREATE TABLE action_receipt (
    workspace_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    caller_run_id TEXT,
    request_id TEXT NOT NULL CHECK (request_id <> ''),
    payload_hash BLOB NOT NULL CHECK (length(payload_hash) = 32),
    response TEXT NOT NULL CHECK (json_valid(response)),
    run_id TEXT,
    created_at INTEGER NOT NULL,
    human_id TEXT AS (CASE WHEN caller_run_id IS NULL THEN actor_id END),
    FOREIGN KEY (workspace_id, human_id) REFERENCES workspace (workspace_id, owner_actor_id),
    FOREIGN KEY (workspace_id, caller_run_id, actor_id) REFERENCES run (workspace_id, id, actor_id),
    FOREIGN KEY (workspace_id, run_id) REFERENCES run (workspace_id, id)
) STRICT;

CREATE UNIQUE INDEX request_key ON action_receipt
    (workspace_id, actor_id, coalesce(caller_run_id, ''), request_id);
