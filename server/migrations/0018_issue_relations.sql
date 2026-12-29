CREATE TABLE issue_relation (
    workspace_id TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    CHECK (first_id < second_id),
    PRIMARY KEY (workspace_id, first_id, second_id),
    FOREIGN KEY (workspace_id, first_id) REFERENCES issue (workspace_id, id),
    FOREIGN KEY (workspace_id, second_id) REFERENCES issue (workspace_id, id)
) STRICT;

CREATE INDEX reverse_relation ON issue_relation (workspace_id, second_id, first_id);

CREATE VIEW related_issue AS
    SELECT workspace_id, first_id AS issue_id, second_id AS related_id FROM issue_relation
    UNION ALL
    SELECT workspace_id, second_id, first_id FROM issue_relation;
