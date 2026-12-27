-- A withdrawn request can have an earlier human decision, but no response
-- reached the runtime. Keep that distinction even after the run ends.
ALTER TABLE approval ADD COLUMN withdrawn_at INTEGER CHECK (
    withdrawn_at IS NULL OR (decision IS NOT NULL AND responded_at IS NULL)
);

CREATE TRIGGER approval_withdrawal_immutable BEFORE UPDATE OF withdrawn_at ON approval
WHEN OLD.withdrawn_at IS NOT NULL AND NEW.withdrawn_at IS NOT OLD.withdrawn_at
BEGIN
    SELECT RAISE(ABORT, 'immutable_approval');
END;

DROP INDEX awaiting_response;
CREATE INDEX awaiting_response ON approval (workspace_id, run_id, created_at)
    WHERE responded_at IS NULL AND withdrawn_at IS NULL;
