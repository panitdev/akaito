-- Delivery is independent of message.delivery, which belongs to human input.
-- A future human sender has no caller run and may address several actors.
CREATE TABLE agent_call (
    seq INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    department_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    caller_run_id TEXT,
    target_actor_id TEXT,
    target_run_id TEXT,
    state TEXT NOT NULL CHECK (state IN ('pending', 'delivered', 'missed')),
    -- Keep the original sender label stable across renames and retries.
    input_prefix TEXT NOT NULL,
    mode TEXT CHECK (mode IN ('queued', 'steer', 'prompt')),
    created_at INTEGER NOT NULL,
    finished_at INTEGER,
    CHECK ((state = 'pending') = (finished_at IS NULL)),
    CHECK (state = 'missed' OR target_actor_id IS NOT NULL),
    CHECK (target_run_id IS NULL OR target_actor_id IS NOT NULL),
    CHECK (state <> 'delivered' OR mode IS NOT NULL),
    CHECK (mode IS NULL OR target_run_id IS NOT NULL),
    UNIQUE (workspace_id, message_id, target_actor_id),
    FOREIGN KEY (workspace_id, department_id) REFERENCES department (workspace_id, id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES message (workspace_id, id),
    FOREIGN KEY (workspace_id, caller_run_id) REFERENCES run (workspace_id, id),
    FOREIGN KEY (workspace_id, target_actor_id) REFERENCES actor (workspace_id, id),
    FOREIGN KEY (workspace_id, target_run_id, target_actor_id) REFERENCES run (workspace_id, id, actor_id)
) STRICT;

CREATE INDEX calls_by_caller ON agent_call (workspace_id, caller_run_id) WHERE mode IS NOT NULL;
CREATE INDEX department_calls ON agent_call (workspace_id, department_id, seq);
CREATE INDEX pending_calls ON agent_call (workspace_id, target_run_id) WHERE state = 'pending';

-- Both queues share message insertion order. Consumers bind the conversation
-- to the target session, including for a call that starts an idle worker.
CREATE VIEW pending_run_input AS
    SELECT workspace_id, delivery_run_id, conversation_id, initiated_by, seq, id,
           delivery, body, 0 AS is_call
    FROM message INDEXED BY pending_input
    WHERE delivery IN ('prompt', 'queued', 'steer') AND kind = 'comment'
      AND run_id IS NULL AND actor_id = initiated_by
    UNION ALL
    SELECT c.workspace_id, c.target_run_id, m.conversation_id, m.initiated_by, m.seq, m.id,
           c.mode, c.input_prefix || m.body, 1
    FROM agent_call c INDEXED BY pending_calls
    CROSS JOIN message m ON m.workspace_id = c.workspace_id AND m.id = c.message_id
    WHERE c.state = 'pending' AND c.mode IS NOT NULL AND m.kind = 'comment' AND m.run_id = c.caller_run_id;
