-- Keep existing messages, including agent comments, in the work log.
ALTER TABLE message ADD COLUMN stream TEXT NOT NULL DEFAULT 'log'
    CHECK (stream IN ('comments', 'log'));

-- Keep conversation_messages for unfiltered history and older clients.
CREATE INDEX conversation_stream_messages ON message (workspace_id, conversation_id, stream, seq);
