-- Thread pages use insertion order, including when wall clocks disagree.
DROP INDEX conversation_messages;
CREATE INDEX conversation_messages ON message (workspace_id, conversation_id, seq);
DROP INDEX issue_activity;
CREATE INDEX issue_activity ON activity (workspace_id, department_id, issue_id, seq);
CREATE INDEX session_attempts ON run (workspace_id, session_id, seq);
CREATE INDEX issue_attempts ON run (workspace_id, issue_id, seq);

CREATE INDEX departments_by_creation ON department (workspace_id, created_at, id);
CREATE INDEX issues_by_creation ON issue (workspace_id, created_at, id);
CREATE INDEX department_issues_by_creation ON issue (workspace_id, department_id, created_at, id);

-- Match reserve_start's predicates so admission only scans queued starts
-- and issue attempts that still hold a department slot.
CREATE INDEX start_queue ON run (workspace_id, daemon_id) WHERE status = 'queued';
CREATE INDEX busy_issues ON run (workspace_id, department_id)
    WHERE issue_id IS NOT NULL
      AND (status IN ('starting', 'running', 'waiting_approval', 'unknown')
           OR (status = 'canceling' AND started_at IS NOT NULL));
