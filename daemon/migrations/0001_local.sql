-- One private database, one pairing. Never reuse it for another machine.
CREATE TABLE machine (
    workspace_id TEXT PRIMARY KEY,
    daemon_id TEXT NOT NULL,
    origin TEXT NOT NULL,
    token BLOB NOT NULL CHECK (length(token) = 32),
    singleton INTEGER NOT NULL UNIQUE DEFAULT 1 CHECK (singleton = 1)
) STRICT;

CREATE TRIGGER machine_no_update BEFORE UPDATE ON machine
BEGIN SELECT RAISE(ABORT, 'immutable_machine'); END;
CREATE TRIGGER machine_no_delete BEFORE DELETE ON machine
BEGIN SELECT RAISE(ABORT, 'immutable_machine'); END;

CREATE TABLE repository (
    workspace_id TEXT NOT NULL REFERENCES machine (workspace_id),
    id TEXT NOT NULL,
    root TEXT NOT NULL CHECK (root <> ''),
    common_dir TEXT NOT NULL CHECK (common_dir <> ''),
    base_ref TEXT NOT NULL CHECK (base_ref <> ''),
    name TEXT NOT NULL CHECK (name <> ''),
    default_branch TEXT,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, root),
    UNIQUE (workspace_id, common_dir)
) STRICT;

CREATE TRIGGER repository_no_update BEFORE UPDATE ON repository
BEGIN SELECT RAISE(ABORT, 'immutable_repository'); END;
CREATE TRIGGER repository_no_delete BEFORE DELETE ON repository
BEGIN SELECT RAISE(ABORT, 'immutable_repository'); END;

-- Use the issue worktree ID or the coordinator session ID, never a path.
-- Reserve before launch, pin the revision before Git, then mark ready.
CREATE TABLE checkout (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    issue_id TEXT CHECK (issue_id <> ''),
    repository_id TEXT NOT NULL,
    base_revision TEXT CHECK (base_revision <> ''),
    branch TEXT CHECK (branch <> ''),
    state TEXT NOT NULL DEFAULT 'creating' CHECK (state IN ('creating', 'ready')),
    issue_key TEXT AS (coalesce(issue_id, '')),
    CHECK ((branch IS NOT NULL) = (issue_id IS NOT NULL AND base_revision IS NOT NULL)),
    CHECK (state = 'creating' OR base_revision IS NOT NULL),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, issue_id),
    UNIQUE (workspace_id, repository_id, branch),
    UNIQUE (workspace_id, id, repository_id, issue_key),
    FOREIGN KEY (workspace_id, repository_id) REFERENCES repository (workspace_id, id)
) STRICT;

CREATE TRIGGER checkout_binding BEFORE UPDATE ON checkout
WHEN (NEW.workspace_id, NEW.id, NEW.issue_id, NEW.repository_id)
        IS NOT (OLD.workspace_id, OLD.id, OLD.issue_id, OLD.repository_id)
    OR (OLD.base_revision IS NOT NULL AND
        (NEW.base_revision, NEW.branch) IS NOT (OLD.base_revision, OLD.branch))
    OR (OLD.state = 'ready' AND NEW.state IS NOT OLD.state)
BEGIN SELECT RAISE(ABORT, 'immutable_checkout'); END;
CREATE TRIGGER checkout_no_delete BEFORE DELETE ON checkout
BEGIN SELECT RAISE(ABORT, 'retained_checkout'); END;

CREATE TABLE runtime_session (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('coordinator', 'worker')),
    issue_id TEXT CHECK (issue_id <> ''),
    repository_id TEXT NOT NULL,
    checkout_id TEXT NOT NULL,
    runtime TEXT NOT NULL CHECK (runtime IN ('fake', 'codex', 'opencode')),
    native_ref TEXT,
    used INTEGER NOT NULL DEFAULT 0 CHECK (used IN (0, 1)),
    issue_key TEXT AS (coalesce(issue_id, '')),
    CHECK ((role = 'worker') = (issue_id IS NOT NULL)),
    CHECK (role = 'worker' OR id = checkout_id),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, checkout_id),
    FOREIGN KEY (workspace_id, checkout_id, repository_id, issue_key)
        REFERENCES checkout (workspace_id, id, repository_id, issue_key)
) STRICT;

CREATE TRIGGER session_binding BEFORE UPDATE ON runtime_session
WHEN (NEW.workspace_id, NEW.id, NEW.actor_id, NEW.department_id, NEW.role,
      NEW.issue_id, NEW.repository_id, NEW.checkout_id, NEW.runtime)
    IS NOT (OLD.workspace_id, OLD.id, OLD.actor_id, OLD.department_id, OLD.role,
            OLD.issue_id, OLD.repository_id, OLD.checkout_id, OLD.runtime)
    OR (OLD.used = 1 AND NEW.used IS NOT 1)
BEGIN SELECT RAISE(ABORT, 'immutable_session'); END;
CREATE TRIGGER session_no_delete BEFORE DELETE ON runtime_session
BEGIN SELECT RAISE(ABORT, 'retained_session'); END;

CREATE TABLE run (
    workspace_id TEXT NOT NULL REFERENCES machine (workspace_id),
    id TEXT NOT NULL,
    secret BLOB NOT NULL UNIQUE CHECK (length(secret) = 32),
    session_id TEXT,
    checkout_id TEXT,
    phase TEXT NOT NULL DEFAULT 'journaled'
        CHECK (phase IN ('journaled', 'launched', 'finishing', 'terminal', 'unknown')),
    stopping INTEGER NOT NULL DEFAULT 0 CHECK (stopping IN (0, 1)),
    through INTEGER NOT NULL DEFAULT 0 CHECK (through >= 0),
    acked INTEGER NOT NULL DEFAULT 0 CHECK (acked BETWEEN 0 AND through),
    turn_continues INTEGER NOT NULL DEFAULT 0 CHECK (turn_continues IN (0, 1) AND
        (turn_continues = 0 OR acked > 0)),
    -- Stop can arrive before Start. Such a run can never acquire a checkout.
    CHECK ((session_id IS NULL) = (checkout_id IS NULL)),
    CHECK (session_id IS NOT NULL OR (stopping = 1 AND phase <> 'launched')),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, session_id, checkout_id)
        REFERENCES runtime_session (workspace_id, id, checkout_id)
) STRICT;

-- A successful turn awaits the server's decision. Unknown also keeps ownership.
CREATE UNIQUE INDEX active_session ON run (workspace_id, session_id) WHERE phase <> 'terminal';
CREATE UNIQUE INDEX active_writer ON run (workspace_id, checkout_id) WHERE phase <> 'terminal';

CREATE TABLE approval (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    native_id TEXT NOT NULL CHECK (native_id <> ''),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    allowed INTEGER CHECK (allowed IN (0, 1)),
    responded INTEGER NOT NULL DEFAULT 0 CHECK (responded IN (0, 1)),
    CHECK ((allowed IS NOT NULL) = (responded = 1)),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, run_id, native_id),
    UNIQUE (workspace_id, run_id, id),
    UNIQUE (workspace_id, run_id, id, allowed),
    FOREIGN KEY (workspace_id, run_id) REFERENCES run (workspace_id, id)
) STRICT;

CREATE INDEX approval_expiry ON approval (workspace_id, expires_at) WHERE responded = 0;
CREATE TRIGGER approval_binding BEFORE UPDATE ON approval
WHEN (NEW.workspace_id, NEW.id, NEW.run_id, NEW.native_id, NEW.expires_at)
    IS NOT (OLD.workspace_id, OLD.id, OLD.run_id, OLD.native_id, OLD.expires_at)
    OR (OLD.responded = 1 AND (NEW.allowed, NEW.responded) IS NOT (OLD.allowed, OLD.responded))
BEGIN SELECT RAISE(ABORT, 'immutable_approval'); END;
CREATE TRIGGER approval_no_delete BEFORE DELETE ON approval
BEGIN SELECT RAISE(ABORT, 'retained_approval'); END;

-- Input uses the message ID and immutable body. Steering may later become
-- a prompt, so exclude delivery mode from its payload. Respond uses the
-- approval ID. Persist actual outcomes independently of acknowledgements.
CREATE TABLE command (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('start', 'stop', 'input', 'respond')),
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object'
        AND instr(payload, char(0)) = 0 AND length(CAST(payload AS BLOB)) <= 8388608),
    completed INTEGER NOT NULL DEFAULT 0 CHECK (completed IN (0, 1)),
    acked INTEGER NOT NULL DEFAULT 0 CHECK (acked IN (0, 1)),
    launch INTEGER CHECK (launch IN (0, 1)),
    delivered INTEGER CHECK (delivered IN (0, 1)),
    allowed INTEGER CHECK (allowed IN (0, 1)),
    approval_id TEXT AS (CASE WHEN kind = 'respond' THEN id END),
    CHECK ((launch IS NOT NULL) = (kind = 'start' AND acked = 1)),
    CHECK ((delivered IS NOT NULL) = (kind = 'input' AND completed = 1)),
    CHECK ((allowed IS NOT NULL) = (kind = 'respond' AND completed = 1)),
    CHECK (acked = 0 OR kind IN ('start', 'stop') OR delivered IS 1
        OR (kind = 'respond' AND completed = 1)),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, run_id) REFERENCES run (workspace_id, id),
    FOREIGN KEY (workspace_id, run_id, approval_id) REFERENCES approval (workspace_id, run_id, id),
    FOREIGN KEY (workspace_id, run_id, id, allowed)
        REFERENCES approval (workspace_id, run_id, id, allowed)
) STRICT;

CREATE UNIQUE INDEX control_command ON command (workspace_id, run_id, kind)
    WHERE kind IN ('start', 'stop');
CREATE TRIGGER command_binding BEFORE UPDATE ON command
WHEN (NEW.workspace_id, NEW.id, NEW.run_id, NEW.kind, NEW.payload)
    IS NOT (OLD.workspace_id, OLD.id, OLD.run_id, OLD.kind, OLD.payload)
    OR (OLD.completed = 1 AND
        (NEW.completed, NEW.delivered, NEW.allowed) IS NOT (OLD.completed, OLD.delivered, OLD.allowed))
    OR (OLD.acked = 1 AND (NEW.acked IS NOT 1 OR NEW.launch IS NOT OLD.launch))
BEGIN SELECT RAISE(ABORT, 'immutable_command'); END;
CREATE TRIGGER command_no_delete BEFORE DELETE ON command
BEGIN SELECT RAISE(ABORT, 'retained_command'); END;

-- The initial launch requires an acknowledged Start. A server-confirmed
-- continuation resumes the same turn loop, never a new runtime process.
CREATE TRIGGER run_initial BEFORE INSERT ON run
WHEN NEW.phase IS NOT 'journaled' OR NEW.through IS NOT 0
BEGIN SELECT RAISE(ABORT, 'invalid_initial_run'); END;

CREATE TRIGGER run_binding BEFORE UPDATE ON run
WHEN (NEW.workspace_id, NEW.id, NEW.secret, NEW.session_id, NEW.checkout_id)
    IS NOT (OLD.workspace_id, OLD.id, OLD.secret, OLD.session_id, OLD.checkout_id)
    OR (OLD.stopping = 1 AND NEW.stopping IS NOT 1)
    -- Check NULL before UPDATE OR REPLACE can substitute the column defaults.
    OR NEW.phase IS NULL OR (OLD.phase <> 'journaled' AND NEW.phase IS 'journaled')
    OR (OLD.phase IN ('terminal', 'unknown') AND NEW.phase IS NOT OLD.phase)
    OR NEW.acked IS NULL OR NEW.acked < OLD.acked
    OR (NEW.acked = OLD.acked AND NEW.turn_continues IS NOT OLD.turn_continues)
BEGIN SELECT RAISE(ABORT, 'immutable_run'); END;
CREATE TRIGGER run_no_delete BEFORE DELETE ON run
BEGIN SELECT RAISE(ABORT, 'retained_run'); END;

CREATE TRIGGER run_launch BEFORE UPDATE ON run
WHEN NEW.phase = 'launched' AND OLD.phase <> 'launched'
    AND (NEW.stopping = 1 OR
        NOT EXISTS (SELECT 1 FROM command WHERE workspace_id = OLD.workspace_id AND run_id = OLD.id
                    AND kind = 'start' AND launch = 1)
        OR (OLD.phase = 'finishing' AND (NEW.acked <= OLD.acked
            OR NEW.acked IS NOT NEW.through OR NEW.turn_continues IS NOT 1)))
BEGIN SELECT RAISE(ABORT, 'unconfirmed_launch'); END;

CREATE TABLE run_event (
    workspace_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    seq INTEGER NOT NULL CHECK (seq > 0),
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object'
        AND instr(payload, char(0)) = 0 AND length(CAST(payload AS BLOB)) <= 8388608),
    PRIMARY KEY (workspace_id, run_id, seq),
    FOREIGN KEY (workspace_id, run_id) REFERENCES run (workspace_id, id)
) STRICT;

-- Appending advances the high-water mark atomically. An acknowledged event
-- may leave the local spool, but its sequence number can never be reused.
CREATE TRIGGER event_next BEFORE INSERT ON run_event
WHEN NOT EXISTS (SELECT 1 FROM run WHERE workspace_id = NEW.workspace_id AND id = NEW.run_id
                 AND through + 1 = NEW.seq)
BEGIN SELECT RAISE(ABORT, 'noncontiguous_event'); END;
CREATE TRIGGER event_advance AFTER INSERT ON run_event
BEGIN
    UPDATE run SET through = NEW.seq WHERE workspace_id = NEW.workspace_id AND id = NEW.run_id;
END;
CREATE TRIGGER run_cursor BEFORE UPDATE OF through ON run
WHEN NEW.through IS NOT OLD.through AND (NEW.through IS NOT OLD.through + 1
    OR NOT EXISTS (SELECT 1 FROM run_event WHERE workspace_id = OLD.workspace_id
                   AND run_id = OLD.id AND seq = NEW.through))
BEGIN SELECT RAISE(ABORT, 'invalid_cursor'); END;
CREATE TRIGGER event_no_update BEFORE UPDATE ON run_event
BEGIN SELECT RAISE(ABORT, 'immutable_event'); END;
CREATE TRIGGER event_retain BEFORE DELETE ON run_event
WHEN OLD.seq > (SELECT acked FROM run WHERE workspace_id = OLD.workspace_id AND id = OLD.run_id)
BEGIN SELECT RAISE(ABORT, 'unacknowledged_event'); END;
