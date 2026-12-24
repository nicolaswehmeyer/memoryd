PRAGMA application_id = 0x6d656d64; -- "memd"

CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value ANY NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE sources (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT    NOT NULL CHECK (kind IN ('document', 'conversation')),
    name       TEXT    NOT NULL UNIQUE,
    title      TEXT,
    collection TEXT,
    created    INTEGER NOT NULL,
    updated    INTEGER NOT NULL,
    meta       TEXT,
    -- The number the next passage or turn gets. Only ever grows, so a reference is never reused.
    next_n     INTEGER NOT NULL
);
CREATE INDEX sources_by_time ON sources (updated);
-- Has everything a filter looks at, so that resolving one does not read the rows.
CREATE INDEX sources_by_label ON sources (collection, kind, created, updated);

CREATE TABLE turns (
    source_id INTEGER NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    n         INTEGER NOT NULL,
    role      TEXT    NOT NULL,
    author    TEXT,
    time      INTEGER NOT NULL,
    PRIMARY KEY (source_id, n)
) WITHOUT ROWID;
CREATE INDEX turns_by_time ON turns (source_id, time);

-- The only copy of all text. Joining the passages of a document or a turn in order gives the original.
-- AUTOINCREMENT, because the vector cache of a running process must never see an id mean another passage.
CREATE TABLE passages (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id INTEGER NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    position  INTEGER NOT NULL,
    n         INTEGER NOT NULL,
    -- Which piece of a long turn this is; always 0 in documents.
    part      INTEGER NOT NULL,
    heading   TEXT    NOT NULL,
    text      TEXT    NOT NULL,
    UNIQUE (source_id, n, part)
);
CREATE INDEX passages_by_position ON passages (source_id, position);

-- What the text index holds for each passage. FTS5 reads this view as its content table, so 'rebuild' and
-- 'integrity-check' work and the analysed text is not stored.
CREATE VIEW passage_index AS
SELECT p.id                                          AS id,
       memoryd_words(coalesce(s.title, ''), l.value) AS title,
       memoryd_words(p.heading, l.value)             AS heading,
       memoryd_words(p.text, l.value)                AS body,
       memoryd_identifiers(coalesce(s.title, ''), p.heading, p.text) AS exact,
       memoryd_words(coalesce(t.author, ''), l.value) AS author
FROM passages p
JOIN sources s ON s.id = p.source_id
LEFT JOIN turns t ON s.kind = 'conversation' AND t.source_id = p.source_id AND t.n = p.n
JOIN meta l ON l.key = 'languages';

CREATE VIRTUAL TABLE passages_fts USING fts5 (
    title, heading, body, exact, author,
    content = 'passage_index',
    content_rowid = 'id',
    tokenize = "unicode61 remove_diacritics 2 tokenchars '_-./\:@#+~$%=&'"
);
INSERT INTO passages_fts (passages_fts, rank) VALUES ('secure-delete', 1);

-- Unit length, little-endian f32. `seq` lets a cache load only what was added since.
CREATE TABLE vectors (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    passage_id INTEGER NOT NULL UNIQUE REFERENCES passages (id) ON DELETE CASCADE,
    embedding  BLOB    NOT NULL
);

-- Passages the caller has given no vector yet, so that finding them does not read all others.
CREATE TABLE passages_without_vector (
    passage_id INTEGER PRIMARY KEY REFERENCES passages (id) ON DELETE CASCADE
);

CREATE TABLE entities (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    key         TEXT    NOT NULL UNIQUE,
    kind        TEXT,
    attrs       TEXT,
    -- 0 when it only exists because an observation named it; it goes with the last such observation.
    declared    INTEGER NOT NULL,
    merged_into INTEGER REFERENCES entities (id)
);
CREATE INDEX entities_by_merge ON entities (merged_into) WHERE merged_into IS NOT NULL;

CREATE TABLE names (
    entity_id  INTEGER NOT NULL REFERENCES entities (id) ON DELETE CASCADE,
    -- 0 is the display name, aliases follow in the order given.
    position   INTEGER NOT NULL,
    name       TEXT    NOT NULL,
    normalized TEXT    NOT NULL,
    PRIMARY KEY (entity_id, position)
) WITHOUT ROWID;
CREATE INDEX names_by_normalized ON names (normalized);

-- The distinct words of the names, to find an entity by any of them.
CREATE TABLE name_words (
    entity_id INTEGER NOT NULL REFERENCES entities (id) ON DELETE CASCADE,
    word      TEXT    NOT NULL,
    PRIMARY KEY (entity_id, word)
) WITHOUT ROWID;
CREATE INDEX name_words_by_word ON name_words (word);

CREATE TABLE relations (
    name           TEXT PRIMARY KEY,
    kind           TEXT NOT NULL CHECK (kind IN ('state', 'event')),
    half_life_days REAL
) WITHOUT ROWID;

-- Derived from observations. Entities are the ones left after merging.
CREATE TABLE edges (
    id           INTEGER PRIMARY KEY,
    subject_id   INTEGER NOT NULL REFERENCES entities (id),
    relation     TEXT    NOT NULL,
    object_id    INTEGER REFERENCES entities (id),
    object_value TEXT,
    count        INTEGER NOT NULL,
    -- As of last_seen; the decay since then is applied when it is read.
    weight       REAL    NOT NULL,
    valid_from   INTEGER NOT NULL,
    last_seen    INTEGER NOT NULL,
    valid_to     INTEGER,
    CHECK ((object_id IS NULL) <> (object_value IS NULL))
);
CREATE INDEX edges_by_subject ON edges (subject_id, relation, object_id, object_value);
CREATE INDEX edges_by_object ON edges (object_id) WHERE object_id IS NOT NULL;
CREATE INDEX edges_open ON edges (subject_id, relation) WHERE valid_to IS NULL;

-- Subject and object are the entities the caller named, which is what makes a merge reversible.
CREATE TABLE observations (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    subject_id   INTEGER NOT NULL REFERENCES entities (id),
    relation     TEXT    NOT NULL,
    object_id    INTEGER REFERENCES entities (id),
    object_value TEXT,
    at           INTEGER NOT NULL,
    weight       REAL    NOT NULL,
    source_id    INTEGER REFERENCES sources (id),
    -- The passage or turn within the source; NULL when only the source is known.
    n            INTEGER,
    edge_id      INTEGER REFERENCES edges (id) ON DELETE SET NULL,
    CHECK ((object_id IS NULL) <> (object_value IS NULL)),
    CHECK (n IS NULL OR source_id IS NOT NULL)
);
CREATE INDEX observations_by_subject ON observations (subject_id, relation, at);
CREATE INDEX observations_by_object ON observations (object_id) WHERE object_id IS NOT NULL;
CREATE INDEX observations_by_source ON observations (source_id, n) WHERE source_id IS NOT NULL;
CREATE INDEX observations_by_edge ON observations (edge_id, at);
