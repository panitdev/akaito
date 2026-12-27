-- Switching the home runtime or repository creates a new session.
-- An unknown owner still reserves the department across that change.
CREATE UNIQUE INDEX active_home ON run (workspace_id, department_id)
    WHERE issue_id IS NULL
      AND status IN ('queued','starting','running','waiting_approval','canceling','unknown');
