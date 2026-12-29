-- The asking worker can finish and resume while its question is open.
-- Keep delivery history separate from whether the question needs an answer.
ALTER TABLE agent_call ADD COLUMN open_question INTEGER NOT NULL DEFAULT 0;
CREATE INDEX open_questions ON agent_call (workspace_id, department_id, target_run_id)
    WHERE open_question = 1;

CREATE VIEW open_worker_question AS
    SELECT q.seq, q.workspace_id, q.department_id, q.target_run_id, q.state,
           w.actor_id AS worker_id, w.issue_id
    FROM agent_call q
    JOIN run w ON w.workspace_id = q.workspace_id AND w.id = q.caller_run_id
    WHERE q.open_question = 1;

-- Both initial prompts and follow-ups confirm human delivery here. A
-- repeated acknowledgement must never answer a subsequent question.
CREATE TRIGGER human_answer AFTER UPDATE OF delivery ON message
WHEN NEW.delivery = 'delivered' AND OLD.delivery <> 'delivered'
BEGIN
    UPDATE agent_call SET open_question = 0 WHERE seq IN (
        SELECT q.seq FROM open_worker_question q JOIN run r
          ON r.workspace_id = q.workspace_id AND r.actor_id = q.worker_id
        WHERE r.workspace_id = NEW.workspace_id AND r.id = NEW.delivery_run_id
    );
END;

CREATE TRIGGER retire_worker_question AFTER UPDATE OF retired_at ON actor
WHEN NEW.retired_at IS NOT NULL AND NEW.kind = 'worker'
BEGIN
    UPDATE agent_call SET open_question = 0 WHERE seq IN (
        SELECT seq FROM open_worker_question
        WHERE workspace_id = NEW.workspace_id AND department_id = NEW.department_id AND worker_id = NEW.id
    );
END;

CREATE TRIGGER finish_issue_question AFTER UPDATE OF status ON issue
WHEN NEW.status IN ('done', 'canceled')
BEGIN
    UPDATE agent_call SET open_question = 0 WHERE seq IN (
        SELECT seq FROM open_worker_question
        WHERE workspace_id = NEW.workspace_id AND department_id = NEW.department_id AND issue_id = NEW.id
    );
END;

-- Project the destination conversation for both offers and receipts.
-- Only a worker writing in its own issue can cross into its department's
-- home. A coordinator's call stays in the addressed worker's issue.
CREATE VIEW call_input AS
    SELECT c.workspace_id, c.target_run_id AS delivery_run_id,
           CASE WHEN c.target_actor_id = d.coordinator_id THEN d.home_id
                ELSE i.id END AS conversation_id,
           m.initiated_by, m.seq, m.id, c.mode AS delivery,
           c.input_prefix || m.body AS body, c.state
    FROM agent_call c
    CROSS JOIN message m ON m.workspace_id = c.workspace_id AND m.id = c.message_id
    CROSS JOIN department d ON d.workspace_id = c.workspace_id AND d.id = c.department_id
    CROSS JOIN conversation i ON i.workspace_id = d.workspace_id AND i.department_id = d.id
                      AND i.id = m.conversation_id
    CROSS JOIN actor w ON w.workspace_id = i.workspace_id AND w.issue_id = i.issue_id
                      AND w.id = CASE WHEN c.target_actor_id = d.coordinator_id
                                      THEN m.actor_id ELSE c.target_actor_id END
    WHERE c.mode IS NOT NULL AND m.kind = 'comment' AND m.run_id = c.caller_run_id
      AND (c.target_actor_id = d.coordinator_id OR m.actor_id = d.coordinator_id);

DROP VIEW pending_run_input;
CREATE VIEW pending_run_input AS
    SELECT workspace_id, delivery_run_id, conversation_id, initiated_by, seq, id,
           delivery, body, 0 AS is_call
    FROM message INDEXED BY pending_input
    WHERE delivery IN ('prompt', 'queued', 'steer') AND kind = 'comment'
      AND run_id IS NULL AND actor_id = initiated_by
    UNION ALL
    SELECT workspace_id, delivery_run_id, conversation_id, initiated_by, seq, id,
           delivery, body, 1
    FROM call_input WHERE state = 'pending';
