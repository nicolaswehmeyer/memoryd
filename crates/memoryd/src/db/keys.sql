-- An id of the caller for a turn, unique within its conversation.
ALTER TABLE turns ADD COLUMN key TEXT;
CREATE UNIQUE INDEX turns_by_key ON turns (source_id, key) WHERE key IS NOT NULL;
