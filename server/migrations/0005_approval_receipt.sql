-- A human may allow a request that expires before the daemon responds.
-- Earlier receipts recorded only the timestamp. Leave their outcome unknown.
ALTER TABLE approval ADD COLUMN allowed INTEGER CHECK (
    allowed IS NULL OR (responded_at IS NOT NULL AND allowed IN (0, 1)
        AND (allowed = 0 OR decision IS 'allow_once'))
);

CREATE TRIGGER approval_receipt_insert AFTER INSERT ON approval
WHEN NEW.responded_at IS NOT NULL AND NEW.allowed IS NULL
BEGIN
    SELECT RAISE(ABORT, 'missing_approval_outcome');
END;

-- The existing approval_immutable trigger already freezes responded_at.
CREATE TRIGGER approval_receipt_update AFTER UPDATE OF responded_at, allowed ON approval
BEGIN
    SELECT RAISE(ABORT, 'missing_approval_outcome')
    WHERE OLD.responded_at IS NULL AND NEW.responded_at IS NOT NULL AND NEW.allowed IS NULL;
    SELECT RAISE(ABORT, 'immutable_approval')
    WHERE OLD.responded_at IS NOT NULL AND NEW.allowed IS NOT OLD.allowed;
END;
