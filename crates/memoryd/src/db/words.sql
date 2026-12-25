-- The short words of the text index, in a store with a language that writes compounds as one word. What a compound is made
-- of is looked up here, many words at a time, which takes far longer in the index itself.
CREATE TABLE words (word TEXT PRIMARY KEY) WITHOUT ROWID;
-- They are collected when the index is built again.
DELETE FROM meta WHERE key = 'analysis';
