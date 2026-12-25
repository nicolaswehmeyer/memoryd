-- How a passage is written, as `Written::code` has it. A passage without a row is in the language of what does not tell its
-- own: English, or the first one of those that were chosen for the store. So a store in one language has no rows.
CREATE TABLE passage_languages (
    passage_id INTEGER PRIMARY KEY,
    languages  INTEGER NOT NULL
);
-- English alone was the default, which is now to tell the language of every passage.
UPDATE meta SET value = 'auto' WHERE key = 'languages' AND value = 'en';

DROP VIEW passage_index;
CREATE VIEW passage_index AS
SELECT p.id                                                       AS id,
       memoryd_words(coalesce(s.title, ''), w.languages, l.value) AS title,
       memoryd_words(p.heading, w.languages, l.value)             AS heading,
       memoryd_body(p.text, t.time, w.languages, l.value)         AS body,
       memoryd_identifiers(coalesce(s.title, ''), p.heading, p.text) AS exact,
       memoryd_words(coalesce(t.author, ''), w.languages, l.value) AS author,
       memoryd_hints(coalesce(whole.text, ''), coalesce(own.text, ''), w.languages, l.value) AS hints,
       memoryd_ends(coalesce(s.title, ''), p.heading, p.text, w.languages, l.value) AS ends,
       w.languages                                                AS languages
FROM passages p
JOIN sources s ON s.id = p.source_id
LEFT JOIN turns t ON s.kind = 'conversation' AND t.source_id = p.source_id AND t.n = p.n
LEFT JOIN hints whole ON whole.source_id = p.source_id AND whole.n = -1
-- The first piece stands for a long turn, so that its hints count once.
LEFT JOIN hints own ON p.part = 0 AND own.source_id = p.source_id AND own.n = p.n
LEFT JOIN passage_languages w ON w.passage_id = p.id
JOIN meta l ON l.key = 'languages';
-- The index has the language of every word, so it is built again.
DELETE FROM meta WHERE key = 'analysis';
