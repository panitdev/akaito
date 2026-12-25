-- Retained runs and receipts leave the replay indexes when confirmed.
CREATE INDEX replay_run ON run (workspace_id, id)
    WHERE phase <> 'terminal' OR acked < through;

-- Within a run, preserve command priority and the implicit rowid tie-breaker.
-- Incomplete input and response attempts have nothing to acknowledge.
CREATE INDEX replay_command ON command (workspace_id, run_id,
    CASE kind WHEN 'stop' THEN 0 WHEN 'start' THEN 1 WHEN 'input' THEN 2 ELSE 3 END)
    WHERE acked = 0 AND (kind IN ('start', 'stop') OR delivered = 1 OR allowed IS NOT NULL);
