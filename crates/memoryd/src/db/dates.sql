-- The words of a turn get the dates it means by `last week` or `two months ago`, counted from its own time.
DROP VIEW passage_index;
CREATE VIEW passage_index AS
SELECT p.id                                          AS id,
       memoryd_words(coalesce(s.title, ''), l.value) AS title,
       memoryd_words(p.heading, l.value)             AS heading,
       memoryd_body(p.text, t.time, l.value)         AS body,
       memoryd_identifiers(coalesce(s.title, ''), p.heading, p.text) AS exact,
       memoryd_words(coalesce(t.author, ''), l.value) AS author
FROM passages p
JOIN sources s ON s.id = p.source_id
LEFT JOIN turns t ON s.kind = 'conversation' AND t.source_id = p.source_id AND t.n = p.n
JOIN meta l ON l.key = 'languages';
