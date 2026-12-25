-- Create each workspace and both actors in one transaction. The deferred
-- references enforce the actor roles and workspace at commit.
CREATE TABLE workspace (
    workspace_id TEXT PRIMARY KEY,
    owner_identity_id TEXT NOT NULL CHECK (owner_identity_id <> ''),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 120
                              AND name = trim(name) AND instr(name, char(0)) = 0),
    owner_actor_id TEXT NOT NULL,
    system_actor_id TEXT NOT NULL,
    owner_kind TEXT GENERATED ALWAYS AS ('human') VIRTUAL,
    system_kind TEXT GENERATED ALWAYS AS ('system') VIRTUAL,
    FOREIGN KEY (workspace_id, owner_actor_id, owner_kind)
        REFERENCES actor (workspace_id, id, kind) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (workspace_id, system_actor_id, system_kind)
        REFERENCES actor (workspace_id, id, kind) DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE INDEX workspace_by_owner ON workspace (owner_identity_id, workspace_id);

CREATE TABLE actor (
    workspace_id TEXT NOT NULL REFERENCES workspace (workspace_id) ON DELETE RESTRICT,
    id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('human', 'system')),
    name TEXT NOT NULL CHECK (length(name) > 0),
    name_key TEXT NOT NULL CHECK (length(name_key) > 0),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, kind),
    UNIQUE (workspace_id, kind)
) STRICT;

CREATE TRIGGER workspace_owner_immutable
BEFORE UPDATE OF owner_identity_id ON workspace
WHEN NEW.owner_identity_id <> OLD.owner_identity_id
BEGIN
    SELECT RAISE(ABORT, 'immutable_workspace_owner');
END;

CREATE TRIGGER actor_identity_immutable
BEFORE UPDATE OF workspace_id, id, kind ON actor
WHEN NEW.workspace_id <> OLD.workspace_id OR NEW.id <> OLD.id OR NEW.kind <> OLD.kind
BEGIN
    SELECT RAISE(ABORT, 'immutable_actor_identity');
END;

CREATE TRIGGER actor_no_delete
BEFORE DELETE ON actor
BEGIN
    SELECT RAISE(ABORT, 'actor_deletion_forbidden');
END;
