-- Keep the cursor to reconcile a server still waiting for the withdrawal.
ALTER TABLE approval ADD COLUMN withdrawn_seq INTEGER
    CHECK (withdrawn_seq IS NULL OR (withdrawn_seq > 0 AND responded = 0));

CREATE TRIGGER approval_withdrawal_immutable BEFORE UPDATE OF withdrawn_seq ON approval
WHEN OLD.withdrawn_seq IS NOT NULL AND NEW.withdrawn_seq IS NOT OLD.withdrawn_seq
BEGIN SELECT RAISE(ABORT, 'immutable_approval'); END;
