-- Built on request, see `Store::set_typeahead`. Words as they are written and not as stems, with the starts of two to
-- four letters looked up directly. A passage has an entry with its title and author, and the title of a source one of
-- its own under the negative id of the source.
CREATE VIEW typeahead_passages AS
SELECT p.id AS id,
       memoryd_spelled(coalesce(s.title, ''), coalesce(t.author, ''), p.text) AS words
FROM passages p
JOIN sources s ON s.id = p.source_id
LEFT JOIN turns t ON t.source_id = p.source_id AND t.n = p.n;
-- Only read as a whole, because an id cannot be looked up in it.
CREATE VIEW typeahead_index AS
SELECT id, words FROM typeahead_passages
UNION ALL
SELECT -id, memoryd_spelled(title, '', '') FROM sources WHERE title IS NOT NULL;

-- Without positions, which only phrases need. The words are clean already, so the tokenizer has nothing to decide.
CREATE VIRTUAL TABLE typeahead_fts USING fts5 (
    words,
    content = 'typeahead_index',
    content_rowid = 'id',
    detail = none,
    columnsize = 0,
    prefix = '2 3 4',
    tokenize = 'ascii'
);
INSERT INTO typeahead_fts (typeahead_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO typeahead_fts (typeahead_fts) VALUES ('rebuild');

CREATE TRIGGER typeahead_passage_added AFTER INSERT ON passages BEGIN
    INSERT INTO typeahead_fts (rowid, words) SELECT id, words FROM typeahead_passages WHERE id = new.id;
END;
CREATE TRIGGER typeahead_passage_removed BEFORE DELETE ON passages BEGIN
    INSERT INTO typeahead_fts (typeahead_fts, rowid, words)
    SELECT 'delete', id, words FROM typeahead_passages WHERE id = old.id;
END;
CREATE TRIGGER typeahead_source_added AFTER INSERT ON sources WHEN new.title IS NOT NULL BEGIN
    INSERT INTO typeahead_fts (rowid, words) VALUES (-new.id, memoryd_spelled(new.title, '', ''));
END;
CREATE TRIGGER typeahead_source_removed BEFORE DELETE ON sources WHEN old.title IS NOT NULL BEGIN
    INSERT INTO typeahead_fts (typeahead_fts, rowid, words)
    VALUES ('delete', -old.id, memoryd_spelled(old.title, '', ''));
END;
CREATE TRIGGER typeahead_title_leaves BEFORE UPDATE OF title ON sources BEGIN
    INSERT INTO typeahead_fts (typeahead_fts, rowid, words)
    SELECT 'delete', id, words FROM typeahead_passages
    WHERE id IN (SELECT id FROM passages WHERE source_id = old.id);
    INSERT INTO typeahead_fts (typeahead_fts, rowid, words)
    SELECT 'delete', -old.id, memoryd_spelled(old.title, '', '') WHERE old.title IS NOT NULL;
END;
CREATE TRIGGER typeahead_title_comes AFTER UPDATE OF title ON sources BEGIN
    INSERT INTO typeahead_fts (rowid, words) SELECT id, words FROM typeahead_passages
    WHERE id IN (SELECT id FROM passages WHERE source_id = new.id);
    INSERT INTO typeahead_fts (rowid, words)
    SELECT -new.id, memoryd_spelled(new.title, '', '') WHERE new.title IS NOT NULL;
END;
CREATE TRIGGER typeahead_author_leaves BEFORE UPDATE OF author ON turns BEGIN
    INSERT INTO typeahead_fts (typeahead_fts, rowid, words)
    SELECT 'delete', id, words FROM typeahead_passages
    WHERE id IN (SELECT id FROM passages WHERE source_id = old.source_id AND n = old.n);
END;
CREATE TRIGGER typeahead_author_comes AFTER UPDATE OF author ON turns BEGIN
    INSERT INTO typeahead_fts (rowid, words) SELECT id, words FROM typeahead_passages
    WHERE id IN (SELECT id FROM passages WHERE source_id = new.source_id AND n = new.n);
END;
