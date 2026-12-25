-- Text of the caller that helps to find a passage and is never returned. `n` is the number of a passage or a turn, or -1
-- for the source as a whole.
CREATE TABLE hints (
    source_id INTEGER NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    n         INTEGER NOT NULL,
    text      TEXT    NOT NULL,
    PRIMARY KEY (source_id, n)
) WITHOUT ROWID;

DROP TABLE passages_fts;
DROP VIEW passage_index;
CREATE VIEW passage_index AS
SELECT p.id                                          AS id,
       memoryd_words(coalesce(s.title, ''), l.value) AS title,
       memoryd_words(p.heading, l.value)             AS heading,
       memoryd_body(p.text, t.time, l.value)         AS body,
       memoryd_identifiers(coalesce(s.title, ''), p.heading, p.text) AS exact,
       memoryd_words(coalesce(t.author, ''), l.value) AS author,
       memoryd_hints(coalesce(whole.text, ''), coalesce(own.text, ''), l.value) AS hints,
       memoryd_ends(coalesce(s.title, ''), p.heading, p.text, l.value) AS ends
FROM passages p
JOIN sources s ON s.id = p.source_id
LEFT JOIN turns t ON s.kind = 'conversation' AND t.source_id = p.source_id AND t.n = p.n
LEFT JOIN hints whole ON whole.source_id = p.source_id AND whole.n = -1
-- The first piece stands for a long turn, so that its hints count once.
LEFT JOIN hints own ON p.part = 0 AND own.source_id = p.source_id AND own.n = p.n
JOIN meta l ON l.key = 'languages';

CREATE VIRTUAL TABLE passages_fts USING fts5 (
    title, heading, body, exact, author, hints, ends,
    content = 'passage_index',
    content_rowid = 'id',
    tokenize = "unicode61 remove_diacritics 2 tokenchars '_-./\:@#+~$%=&'"
);
INSERT INTO passages_fts (passages_fts, rank) VALUES ('secure-delete', 1);
-- An index of no known analysis is built again before anything else happens.
DELETE FROM meta WHERE key = 'analysis';
