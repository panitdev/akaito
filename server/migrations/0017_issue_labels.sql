ALTER TABLE issue ADD COLUMN priority TEXT NOT NULL DEFAULT 'none'
    CHECK (priority IN ('none', 'urgent', 'high', 'medium', 'low'));

CREATE TABLE label (
    workspace_id TEXT NOT NULL REFERENCES workspace (workspace_id),
    name_key TEXT NOT NULL CHECK (name_key <> ''),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
    PRIMARY KEY (workspace_id, name_key)
) STRICT;

CREATE TABLE issue_label (
    workspace_id TEXT NOT NULL,
    issue_id TEXT NOT NULL,
    name_key TEXT NOT NULL,
    PRIMARY KEY (workspace_id, issue_id, name_key),
    FOREIGN KEY (workspace_id, issue_id) REFERENCES issue (workspace_id, id),
    FOREIGN KEY (workspace_id, name_key) REFERENCES label (workspace_id, name_key)
) STRICT;

CREATE INDEX label_issues ON issue_label (workspace_id, name_key);
