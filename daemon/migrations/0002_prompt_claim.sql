-- A declined steer has no prompt claim yet. A confirmed continuation
-- permits one prompt submission, even before the runtime starts emitting.
ALTER TABLE command ADD COLUMN prompt_after INTEGER CHECK (
    prompt_after IS NULL OR (kind = 'input' AND prompt_after > 0)
);

CREATE UNIQUE INDEX continuation_prompt ON command (workspace_id, run_id, prompt_after)
    WHERE prompt_after IS NOT NULL;

-- Journal the immutable input body first, then claim its prompt in the
-- same transaction. Never assign a prompt to a completed steer.
CREATE TRIGGER prompt_initial BEFORE INSERT ON command
WHEN NEW.prompt_after IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'invalid_initial_prompt'); END;

CREATE TRIGGER prompt_claim BEFORE UPDATE OF prompt_after ON command
WHEN NEW.prompt_after IS NOT OLD.prompt_after AND (
    OLD.prompt_after IS NOT NULL OR OLD.completed = 1 OR NEW.completed = 1
    OR NOT EXISTS (
        SELECT 1 FROM run WHERE workspace_id = NEW.workspace_id AND id = NEW.run_id
        AND phase = 'launched' AND stopping = 0 AND turn_continues = 1
        AND acked = through AND acked = NEW.prompt_after
    )
)
BEGIN SELECT RAISE(ABORT, 'invalid_prompt_claim'); END;
