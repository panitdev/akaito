-- M1 machine rows have no credentials and cannot connect.
ALTER TABLE daemon ADD COLUMN credential_hash BLOB CHECK (length(credential_hash) = 32);
ALTER TABLE daemon ADD COLUMN paired_at INTEGER;
ALTER TABLE daemon ADD COLUMN last_seen_at INTEGER;
ALTER TABLE daemon ADD COLUMN connection_id TEXT CHECK (connection_id IS NULL OR
    (length(connection_id) > 0 AND credential_hash IS NOT NULL AND paired_at IS NOT NULL));
ALTER TABLE daemon ADD COLUMN revoked_at INTEGER CHECK (revoked_at IS NULL OR
    (credential_hash IS NULL AND connection_id IS NULL));
ALTER TABLE daemon ADD COLUMN runtimes TEXT NOT NULL DEFAULT '[]'
    CHECK (json_valid(runtimes) AND json_type(runtimes) = 'array' AND instr(runtimes, char(0)) = 0);

CREATE UNIQUE INDEX daemon_credential ON daemon (credential_hash) WHERE credential_hash IS NOT NULL;

CREATE TRIGGER daemon_identity_immutable BEFORE UPDATE ON daemon
WHEN (NEW.workspace_id, NEW.id) <> (OLD.workspace_id, OLD.id)
    OR (OLD.paired_at IS NOT NULL AND NEW.paired_at IS NOT OLD.paired_at)
    OR (OLD.revoked_at IS NOT NULL AND NEW.revoked_at IS NOT OLD.revoked_at)
BEGIN
    SELECT RAISE(ABORT, 'immutable_daemon_identity');
END;

CREATE TRIGGER daemon_no_delete BEFORE DELETE ON daemon
BEGIN
    SELECT RAISE(ABORT, 'daemon_deletion_forbidden');
END;

ALTER TABLE repository ADD COLUMN default_branch TEXT;

CREATE TRIGGER repository_binding_immutable BEFORE UPDATE ON repository
WHEN (NEW.workspace_id, NEW.id, NEW.daemon_id) <> (OLD.workspace_id, OLD.id, OLD.daemon_id)
BEGIN
    SELECT RAISE(ABORT, 'immutable_repository_binding');
END;

CREATE TRIGGER repository_no_delete BEFORE DELETE ON repository
BEGIN
    SELECT RAISE(ABORT, 'repository_deletion_forbidden');
END;

-- Pairing starts without a workspace ID, so the digest alone must be unique.
CREATE TABLE pairing_code (
    workspace_id TEXT NOT NULL,
    code_hash BLOB PRIMARY KEY CHECK (length(code_hash) = 32),
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK (expires_at > created_at),
    used_at INTEGER CHECK (used_at >= created_at AND used_at < expires_at),
    FOREIGN KEY (workspace_id, created_by) REFERENCES workspace (workspace_id, owner_actor_id)
) STRICT;

-- Replacement cannot rebind a pending code or revive a consumed one.
-- Explicit cleanup of spent or expired codes is still allowed.
CREATE TRIGGER pairing_code_no_reissue BEFORE INSERT ON pairing_code
WHEN EXISTS (SELECT 1 FROM pairing_code WHERE code_hash = NEW.code_hash)
BEGIN
    SELECT RAISE(ABORT, 'immutable_pairing_code');
END;

CREATE TRIGGER pairing_code_single_use BEFORE UPDATE ON pairing_code
WHEN (NEW.workspace_id, NEW.code_hash, NEW.created_by, NEW.created_at, NEW.expires_at)
       <> (OLD.workspace_id, OLD.code_hash, OLD.created_by, OLD.created_at, OLD.expires_at)
    OR (OLD.used_at IS NOT NULL AND NEW.used_at IS NOT OLD.used_at)
BEGIN
    SELECT RAISE(ABORT, 'immutable_pairing_code');
END;

-- Start is frozen on dispatch. A queued Start canceled before admission
-- stays unacknowledged. Stop carries only the command and run IDs.
ALTER TABLE command ADD COLUMN payload TEXT CHECK (payload IS NULL OR
    (kind = 'start' AND json_valid(payload) AND json_type(payload) = 'object'
        AND instr(payload, char(0)) = 0));
ALTER TABLE command ADD COLUMN acked_at INTEGER
    CHECK (acked_at IS NULL OR kind = 'stop' OR payload IS NOT NULL);

CREATE INDEX pending_commands ON command (workspace_id, daemon_id, seq) WHERE acked_at IS NULL;

CREATE TRIGGER command_immutable BEFORE UPDATE ON command
WHEN (NEW.seq, NEW.workspace_id, NEW.id, NEW.kind, NEW.created_at)
       <> (OLD.seq, OLD.workspace_id, OLD.id, OLD.kind, OLD.created_at)
    -- The composite FK already rejects nonexistent or foreign bindings.
    OR ((NEW.run_id, NEW.daemon_id) <> (OLD.run_id, OLD.daemon_id)
        AND EXISTS (SELECT 1 FROM run WHERE workspace_id = NEW.workspace_id
                    AND id = NEW.run_id AND daemon_id = NEW.daemon_id))
    OR (OLD.payload IS NOT NULL AND NEW.payload IS NOT OLD.payload)
    OR (OLD.acked_at IS NOT NULL AND NEW.acked_at IS NOT OLD.acked_at)
BEGIN
    SELECT RAISE(ABORT, 'immutable_command');
END;

CREATE TRIGGER command_no_delete BEFORE DELETE ON command
BEGIN
    SELECT RAISE(ABORT, 'command_deletion_forbidden');
END;

ALTER TABLE run ADD COLUMN event_cursor INTEGER NOT NULL DEFAULT 0 CHECK (event_cursor >= 0);

CREATE TABLE run_event (
    workspace_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    seq INTEGER NOT NULL CHECK (seq > 0),
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object'
                                 AND instr(payload, char(0)) = 0),
    created_at INTEGER NOT NULL,
    turn_continues INTEGER NOT NULL DEFAULT 0 CHECK (turn_continues IN (0, 1)),
    PRIMARY KEY (workspace_id, run_id, seq),
    FOREIGN KEY (workspace_id, run_id) REFERENCES run (workspace_id, id)
) STRICT;

CREATE TRIGGER run_event_no_update BEFORE UPDATE ON run_event
BEGIN
    SELECT RAISE(ABORT, 'run_event_is_append_only');
END;

CREATE TRIGGER run_event_no_delete BEFORE DELETE ON run_event
BEGIN
    SELECT RAISE(ABORT, 'run_event_is_append_only');
END;

-- Never acknowledge a gap, including across restarts.
CREATE TRIGGER run_cursor_initial BEFORE INSERT ON run
WHEN NEW.event_cursor IS NOT 0
BEGIN
    SELECT RAISE(ABORT, 'invalid_initial_event_cursor');
END;

-- Check NULL explicitly before UPDATE OR REPLACE can substitute the default.
CREATE TRIGGER run_cursor_contiguous BEFORE UPDATE OF event_cursor ON run
WHEN NEW.event_cursor IS NOT OLD.event_cursor
    AND (NEW.event_cursor IS NOT OLD.event_cursor + 1
         OR NOT EXISTS (SELECT 1 FROM run_event WHERE workspace_id = NEW.workspace_id
                        AND run_id = NEW.id AND seq = NEW.event_cursor))
BEGIN
    SELECT RAISE(ABORT, 'noncontiguous_event_cursor');
END;

-- INSERT OR REPLACE would otherwise reset a previously acknowledged cursor.
CREATE TRIGGER run_cursor_no_delete BEFORE DELETE ON run
WHEN OLD.event_cursor > 0
BEGIN
    SELECT RAISE(ABORT, 'event_cursor_deletion_forbidden');
END;

-- Requests can arrive after expiry. A decision may await daemon acknowledgement
-- while offline, even when the request has since expired or been canceled.
CREATE TABLE approval (
    workspace_id TEXT NOT NULL,
    id TEXT NOT NULL CHECK (length(id) > 0),
    run_id TEXT NOT NULL,
    native_id TEXT NOT NULL CHECK (length(native_id) > 0),
    kind TEXT NOT NULL CHECK (length(kind) > 0),
    summary TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    decision TEXT CHECK (decision IN ('allow_once', 'deny', 'expired', 'canceled')),
    decided_at INTEGER,
    decided_by TEXT,
    responded_at INTEGER,
    CHECK ((decision IS NULL) = (decided_at IS NULL)),
    CHECK ((decided_by IS NOT NULL) = coalesce(decision IN ('allow_once', 'deny'), 0)),
    CHECK (decided_by IS NULL OR (decided_at >= created_at AND decided_at < expires_at)),
    CHECK (decision <> 'expired' OR decided_at >= expires_at),
    CHECK (responded_at IS NULL OR decision IS NOT NULL),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, run_id, native_id),
    FOREIGN KEY (workspace_id, run_id) REFERENCES run (workspace_id, id),
    FOREIGN KEY (workspace_id, decided_by) REFERENCES workspace (workspace_id, owner_actor_id)
) STRICT;

CREATE INDEX pending_approval_expiry ON approval (expires_at) WHERE decision IS NULL;

CREATE TRIGGER approval_immutable BEFORE UPDATE ON approval
WHEN (NEW.workspace_id, NEW.id, NEW.run_id, NEW.native_id, NEW.kind, NEW.summary, NEW.created_at, NEW.expires_at)
       <> (OLD.workspace_id, OLD.id, OLD.run_id, OLD.native_id, OLD.kind, OLD.summary, OLD.created_at, OLD.expires_at)
    OR (OLD.decision IS NOT NULL AND
        (NEW.decision, NEW.decided_at, NEW.decided_by) IS NOT (OLD.decision, OLD.decided_at, OLD.decided_by))
    OR (OLD.responded_at IS NOT NULL AND NEW.responded_at IS NOT OLD.responded_at)
BEGIN
    SELECT RAISE(ABORT, 'immutable_approval');
END;

CREATE TRIGGER approval_no_delete BEFORE DELETE ON approval
BEGIN
    SELECT RAISE(ABORT, 'approval_deletion_forbidden');
END;
