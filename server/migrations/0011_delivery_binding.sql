-- A message can precede its run inside a transaction. The existing
-- deferred foreign key checks existence at commit. Check the conversation
-- on whichever side of the binding is written last, including replacement.
CREATE INDEX delivery_target ON message (workspace_id, delivery_run_id)
    WHERE delivery_run_id IS NOT NULL;

CREATE VIEW mismatched_delivery AS
    SELECT m.seq, m.workspace_id, m.delivery_run_id, r.session_id
      FROM message m
      JOIN run r ON r.workspace_id = m.workspace_id AND r.id = m.delivery_run_id
      JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
     WHERE m.conversation_id <> s.conversation_id;

-- The original CHECK already excludes a target for delivery = 'none'.
CREATE TRIGGER message_delivery_insert AFTER INSERT ON message
WHEN NEW.delivery <> 'none' AND (NEW.delivery_run_id IS NULL OR
    EXISTS (SELECT 1 FROM mismatched_delivery WHERE seq = NEW.seq))
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER message_delivery_update
AFTER UPDATE OF workspace_id, conversation_id, delivery, delivery_run_id ON message
WHEN NEW.delivery <> 'none' AND (NEW.delivery_run_id IS NULL OR
    EXISTS (SELECT 1 FROM mismatched_delivery WHERE seq = NEW.seq))
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER run_delivery_insert AFTER INSERT ON run
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND delivery_run_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER run_delivery_update AFTER UPDATE OF workspace_id, id, session_id ON run
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND delivery_run_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER session_delivery_insert AFTER INSERT ON runtime_session
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND session_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;

CREATE TRIGGER session_delivery_update
AFTER UPDATE OF workspace_id, id, conversation_id ON runtime_session
WHEN EXISTS (SELECT 1 FROM mismatched_delivery
              WHERE workspace_id = NEW.workspace_id AND session_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'invalid_delivery'); END;
