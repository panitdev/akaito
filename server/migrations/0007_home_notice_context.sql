-- One snapshot per home run. Only a new human continuation advances it.
-- Never derive a past offer again from mutable display names.
CREATE TABLE home_notice_context (
    workspace_id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    through_seq INTEGER NOT NULL CHECK (through_seq >= 0),
    message_id TEXT,
    notices TEXT NOT NULL DEFAULT '[]' CHECK (
        json_valid(notices) AND json_type(notices) = 'array'
        AND json_array_length(notices) <= 16 AND instr(notices, char(0)) = 0
    ),
    CHECK (message_id IS NOT NULL OR notices = '[]'),
    PRIMARY KEY (workspace_id, run_id),
    FOREIGN KEY (workspace_id, department_id, run_id)
        REFERENCES run (workspace_id, department_id, coordinator_run_id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES message (workspace_id, id)
) STRICT;

CREATE INDEX home_notices ON message (workspace_id, conversation_id, seq)
    WHERE kind = 'notice';

-- Older starts had no notice cursor. Their next human prompt may repeat
-- recent context once so it can include any outstanding completions.
INSERT INTO home_notice_context (workspace_id, department_id, run_id, through_seq)
SELECT workspace_id, department_id, id, 0 FROM run
WHERE issue_id IS NULL AND status IN ('starting', 'running', 'waiting_approval');
