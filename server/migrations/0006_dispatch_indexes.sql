-- Poll within the authenticated writer transaction without scanning
-- completed attempts, historical responses or delivered messages.
CREATE INDEX machine_run ON run (workspace_id, daemon_id, status, id);
CREATE INDEX awaiting_response ON approval (workspace_id, run_id, created_at)
    WHERE responded_at IS NULL;
CREATE INDEX pending_input ON message (workspace_id, delivery_run_id, seq)
    WHERE delivery IN ('prompt', 'queued', 'steer') AND kind = 'comment' AND run_id IS NULL;
CREATE INDEX workspace_approval_expiry ON approval (workspace_id, expires_at)
    WHERE decision IS NULL;

-- The last boundary determines whether steering is still possible.
CREATE INDEX turn_boundaries ON run_event (workspace_id, run_id, seq)
    WHERE json_extract(payload, '$.type') IN ('turn_started', 'turn_finished');
