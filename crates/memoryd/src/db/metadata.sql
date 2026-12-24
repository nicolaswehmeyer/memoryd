ALTER TABLE sources RENAME COLUMN meta TO metadata;
-- What the caller keeps with a turn, as JSON.
ALTER TABLE turns ADD COLUMN metadata TEXT;
-- Most turns have none, so a filter can skip them.
CREATE INDEX turns_with_metadata ON turns (source_id) WHERE metadata IS NOT NULL;
