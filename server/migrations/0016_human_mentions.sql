-- The daemon journals an input by ID across runs in a workspace. Additional
-- follow-ups for the same message need independent, replayable wire IDs.
ALTER TABLE agent_call ADD COLUMN input_id TEXT;
CREATE UNIQUE INDEX call_input_id ON agent_call (workspace_id, coalesce(input_id, message_id), target_run_id);

-- Keep the message in its source conversation. Only the addressed input
-- crosses between a room and an issue. Agent calls still require the
-- coordinator and the worker of the source issue on opposite ends.
DROP VIEW call_input;
CREATE VIEW call_input AS
    SELECT c.workspace_id, c.target_run_id AS delivery_run_id, dest.id AS conversation_id,
           m.initiated_by, m.seq, m.id, c.mode AS delivery,
           c.input_prefix || m.body AS body, c.state
    FROM agent_call c
    CROSS JOIN message m ON m.workspace_id = c.workspace_id AND m.id = c.message_id
    CROSS JOIN department d ON d.workspace_id = c.workspace_id AND d.id = c.department_id
    CROSS JOIN conversation src ON src.workspace_id = d.workspace_id AND src.department_id = d.id
                               AND src.id = m.conversation_id
    CROSS JOIN actor target ON target.workspace_id = d.workspace_id AND target.department_id = d.id
                           AND target.id = c.target_actor_id
    CROSS JOIN conversation dest ON dest.workspace_id = d.workspace_id AND dest.department_id = d.id
                                AND dest.issue_id IS target.issue_id
    WHERE c.mode IS NOT NULL AND m.kind = 'comment' AND m.run_id IS c.caller_run_id
      AND (
          (m.run_id IS NULL AND m.actor_id = m.initiated_by AND m.delivery = 'none'
           AND (src.kind = 'home' OR (m.stream = 'comments' AND
                (target.id = d.coordinator_id OR target.issue_id = src.issue_id))))
          OR (m.run_id IS NOT NULL AND src.kind = 'issue' AND (
              (m.actor_id = d.coordinator_id AND target.issue_id = src.issue_id)
              OR (target.id = d.coordinator_id AND EXISTS (
                  SELECT 1 FROM actor w WHERE w.workspace_id = d.workspace_id
                    AND w.department_id = d.id AND w.id = m.actor_id AND w.issue_id = src.issue_id
              ))
          ))
      );

-- Only a new delivery to the asking worker answers a question. A second
-- recipient, late receipt or replay must not close a later question.
CREATE TRIGGER human_call_answer AFTER UPDATE OF state ON agent_call
WHEN NEW.caller_run_id IS NULL AND OLD.state = 'pending' AND NEW.state = 'delivered'
BEGIN
    UPDATE agent_call SET open_question = 0 WHERE seq IN (
        SELECT seq FROM open_worker_question
        WHERE workspace_id = NEW.workspace_id AND department_id = NEW.department_id
          AND worker_id = NEW.target_actor_id
    );
END;
