# Decisions

Choices the design left open, and places where the library does something else than the design says. Each entry has the
decision, the alternatives and the reason. The measurements are from the fixture in `tests/fixtures` or from generated
text; the public benchmarks have not been run yet.

## Differences from the design

### Opening an item is `open_item`

- **Decision:** `Store::open(path, options)` opens a store, `store.open_item(&reference)` opens an item.
- **Alternatives:** the design uses `open` for both; Rust does not allow two functions of the same name on one type.
- **Reason:** a constructor called `open` is what Rust developers expect for a file.

### Vectors are passed as plain data, not through a trait

- **Decision:** `put_vectors(model, &[PassageVector])`, `pending_vectors(limit)` and `Query::vector`. A
  `PassageVector` has a reference, the piece of a long turn, and the numbers.
- **Alternatives:** an embedder trait, which one part of the design mentions; pairs of reference and slice, which another
  part shows.
- **Reason:** a trait would make the library call a model while it writes. A pair cannot say which piece of a long turn a
  vector belongs to.

### `import` takes options

- **Decision:** `Store::import(path, reader, options)`.
- **Reason:** the redaction also runs during an import, so the caller has to be able to choose it.

### The index holds stems, through a view

- **Decision:** the content table of the FTS5 index is a view, `passage_index`, that analyses the text of `passages` with
  two SQL functions the library registers.
- **Alternatives:** index the raw text and only stem the query; store the analysed text; a contentless index.
- **Reason:** without stems in the index, "retries" does not find "retrying". Storing the analysed text would store the
  text twice. Contentless tables that support deletion do not support `secure-delete`. With the view, `rebuild` and
  `integrity-check` work, and a test runs the latter after every kind of write.
- **Consequence:** other tools can read every table of a store, but not that view or its index content.

### The tokenizer has extra token characters

- **Decision:** `unicode61 remove_diacritics 2 tokenchars '_-./\:@#+~$%=&'`.
- **Reason:** with the tokenizer of the design, FTS5 would split `parse_config` in the column `exact` too. The other
  columns only ever receive clean words, so the characters have no effect there.

### Accents are removed before stemming

- **Decision:** text is folded in Rust (NFKD, lowercase, accents of Latin and Greek letters removed, NFC), then stemmed.
- **Alternatives:** leave accents to the tokenizer, after stemming.
- **Reason:** the stemmer would see `café` and `cafe` as different words and could give them stems that do not match. The
  price is that a few suffix rules with accents, mostly French ones, do not apply. Marks of other scripts are kept,
  because they change the letter.

### Short stems match whole words

- **Decision:** a stem is a prefix only from four characters on (`Tuning::min_prefix_chars`).
- **Reason:** `car` as a prefix also finds `carbon`. Inflected forms are found anyway, because the index has stems.

### BM25 is evaluated in Rust

- **Decision:** each term is searched on its own. The weighted number of matches is worked out from the score of
  `bm25()`, the length from `passages_fts_docsize`, and the formula is evaluated with our own inverse document
  frequency, `k1` and `b`.
- **Alternatives:** one query with `OR` and the score of FTS5 divided by a constant.
- **Reason:** the inverse document frequency of FTS5 is zero for a word that occurs in half of the passages, so a store
  with three notes would find nothing. Its `k1` and `b` are compiled in and could not be tuned. Going term by term gives
  the document frequency at the same time. The constants stay at the values of FTS5, 1.2 and 0.75.
- **Open:** a store that mixes short turns with long passages punishes the passages. On the fixture any `b` from 0.2 to
  0.6 raised recall@5 from 0.900 to 0.925, two questions. That is too little to change a default; the benchmarks decide.

### Document frequencies come from `count(*)`, not from `fts5vocab`

- **Reason:** `fts5vocab` counts per token. Adding up the tokens under a prefix counts a passage twice when it has two of
  them, and phrases are not covered.

### Graph and dense hits have gates of their own

- **Decision:** the evidence gate alone would drop every hit that shares no word with the query, which is the point of
  the other two channels. A dense hit passes with a cosine of 0.35 (ask) or 0.6 (inject). An entity named in the query
  passes. A passage found through the graph passes when somebody asked; for injection it also needs the evidence of the
  ask gate.
- **Open:** the two cosine values are guesses. They depend on the embedding model and have to be set per model.

### Small stores are scored as if they had 100 passages

- **Decision:** `Tuning::min_collection`. It applies to the inverse document frequency and to the rule that drops terms
  in more than a quarter of the passages.
- **Reason:** in a store with four passages, a word that occurs in two of them is not a common word.

### Edges have no separate "first seen"

- **Decision:** an edge has `valid_from` and `last_seen`.
- **Reason:** `valid_from` is the time of the first observation for states and events alike, so the two would always be
  equal.

## Details the design left open

### References

- **Numbers are never reused.** `#<n>` is a number given once, not a position. Replacing a document keeps the numbers of
  unchanged passages. A new source starts above the highest number of any deleted source, so a deleted id that comes back
  cannot revive an old reference, and the store does not have to remember which ids were deleted. The first passage is
  `#0`.
- **Ids are unique across documents and conversations**, because `delete_source` and `source` take only an id.

### Documents

- **Passages cover the text without gaps.** Joining them gives the document back, so text is stored once. A heading is
  part of its passage and, as a path, also in the column `heading`.
- **A rest under 200 characters** at the end of a section joins the passage before it. When it is all the section has, it
  joins the next section, so that a heading is never alone.
- **Replacing a document removes facts found in passages that are gone.** The alternative, to attach them to the whole
  document, would keep facts whose evidence no longer exists. `Stored::observations_removed` reports it.

### Conversations

- **`put_turns` appends.** A turn with a time of its own is recognised by time, role, author and text and not stored
  twice, so a growing log can be passed as a whole. Two identical turns in one log stay two turns. Turns without a time
  are always added.

### Languages

- **Languages belong to the store**, because all processes must analyse text the same way. `Options::languages` is used
  when the file is created, `set_languages` changes it later and builds the index again. With several languages every
  distinct stem of a word is indexed.
- **Ten languages** have a list of stop words: Danish, Dutch, English, French, German, Italian, Norwegian, Portuguese,
  Spanish, Swedish.
- **Chinese and Japanese** are indexed as pairs of characters. A run of up to four characters is searched as a phrase, a
  longer one by its pairs. Thai, Lao, Khmer and Burmese are not split into words, so only whole runs are found.

### Graph

- **Entities named by an observation are created** with their id as name, and `Observed::entities_created` lists them.
  They disappear with the last observation about them; entities stored with `put_entity` stay.
- **The same observation counts once.** Same means subject, relation, object, time, weight and source.
- **A state that comes back** gets a second edge, so its history shows both periods. Observations may arrive in any order.
- **Names that are also stop words**, such as Will, are linked only when written exactly like the name.
- **`delete_entity`** exists because forgetting a person needs it.

### Search

- **Equal scores share a rank** in the fusion. Otherwise the order of insertion would decide between equal passages, and
  recency could not.
- **Recency** has a weight of 0.05. It decides between equals and moves a hit near the top by a rank or two. It never
  adds a hit, except those requested with `Query::recent`.
- **`per_source` counts passages.** Neighbouring passages of a document and pieces of one turn become one hit. Different
  turns are never merged, because they have different authors.
- **Entity hits** show their strongest facts as text. With a filter, only facts whose observations pass it are shown.
- **A cut hit is the last one.** If not even one sentence fits it is left out, unless it is the only hit.

### Storage

- **One writing connection behind a lock and up to eight idle read connections.** Readers never wait for the writer.
- **The index is updated by the code, not by triggers.** The title belongs to the entry of every passage, and an entry
  can only be removed while the rows it was made from are unchanged.
- **All vectors are kept in memory** after the first search that uses them, in blocks of 4096. Later searches read only
  what was added. Removing or replacing a vector loads them again. The scan uses scoped threads instead of a thread pool.
- **`application_id`** marks the file, so the database of another program is refused and not changed.
- **Replacing a document** overwrites the old text in the database file, but the write-ahead log is only emptied by a
  deletion, by SQLite's own checkpoints or when the store is closed.
- **A change to the text analysis needs a migration step** with the FTS5 command `rebuild`.
- **Timestamps cannot be outside the years 0 to 9999**, which is what RFC 3339 can express.

### Redaction

- The default replaces formats that are secrets wherever they occur. It does not look for words like `password:`, because
  what follows is too often ordinary text.
- Ids, collections, roles, authors and relation names are not redacted. They are keys, and changing them would break
  references.
