CREATE INDEX pairing_code_expiry ON pairing_code (expires_at);
CREATE INDEX pairing_code_unused ON pairing_code (workspace_id) WHERE used_at IS NULL;
