# Decisions

The choices behind memoryd that have alternatives, and the reasons for the unusual ones. Each entry has the decision,
the alternatives and the reason. The measurements are from the corpora in `tests/fixtures` or from generated text on one
Mac with 30 cores. The fixtures are small and were written for this library: they catch mistakes, they do not
prove quality. That is what the public benchmarks are for.

## The library and its storage

### Opening an item is `open_item`

- **Decision:** `Store::open(path, options)` opens a store, `store.open_item(&reference)` opens an item.
- **Alternatives:** the name `open` for both, which Rust does not allow on one type; another name for the constructor.
- **Reason:** a constructor called `open` is what Rust developers expect for a file.

### Vectors are passed as plain data, not through a trait

- **Decision:** `put_vectors(model, &[PassageVector])`, `pending_vectors(limit)` and `Query::vector`. A
  `PassageVector` has a reference, the piece of a long turn, and the numbers.
- **Alternatives:** a trait for an embedding model that the caller implements; pairs of a reference and a slice.
- **Reason:** a trait would make the library call a model while it writes. A pair cannot say which piece of a long turn
  a vector belongs to.

### `import` takes options

- **Decision:** `Store::import(path, reader, options)`.
- **Alternatives:** an import without options, which always uses the default redaction.
- **Reason:** the redaction also runs during an import, so the caller has to be able to choose it.

### `backup` uses `VACUUM INTO`

- **Decision:** `Store::backup(path)` runs `VACUUM INTO` on a reading connection, into a file with a temporary name that
  is renamed when it is complete.
- **Alternatives:** the online backup API of SQLite; copying the files.
- **Reason:** `VACUUM INTO` reads one snapshot in WAL mode, so writers go on and the copy is the store at one moment.
  The backup API starts over whenever another connection writes, and under steady writes from another process it may
  never finish. The copy also has no free pages, so nothing of deleted text. After a crash in the middle the file SQLite
  wrote can be incomplete, hence the temporary name.
- **Consequence:** a backup is a long read: deletions report `purged: false` meanwhile. The path has to be valid
  Unicode.

### A deletion does not wait for readers

- **Decision:** emptying the write-ahead log is tried for 50 ms after a deletion. Each attempt has a busy timeout of
  zero, and between two attempts the writing connection is free. `purge()` does the same for as long as the busy
  timeout.
- **Alternatives:** one checkpoint with the full busy timeout; a passive checkpoint.
- **Reason:** SQLite waits for readers inside the checkpoint while it holds the write lock. With the full busy timeout a
  deletion during a long export takes 15 seconds, and so does every other write. A passive checkpoint never empties the
  file.

### Readers are closed before the writer

- **Decision:** closing a store closes its reading connections first and the writing one last.
- **Alternatives:** any order, which SQLite allows.
- **Reason:** the last connection to close moves the log into the database file, and one that was opened for reading
  cannot. In the other order a closed store leaves its last writes in `-wal`.

### Files are private

- **Decision:** the library creates the database file itself with mode 0600; SQLite gives its companions the same mode.
  The creation is under a lock of the process, because closing a file drops the POSIX locks the process has on it.
- **Alternatives:** let SQLite create the file, with the permissions the umask gives, which on many systems means that
  every user can read it.
- **Reason:** a store holds conversations and notes of one person.
- **Windows:** the file gets the permissions of its folder, which for a folder in the user's profile means the user.

### The index holds stems, through a view

- **Decision:** the content table of the FTS5 index is a view, `passage_index`, that analyses the text of `passages`
  with two SQL functions the library registers.
- **Alternatives:** index the raw text and only stem the query; store the analysed text; a contentless index.
- **Reason:** without stems in the index, "retries" does not find "retrying". Storing the analysed text would store the
  text twice. Contentless tables that support deletion do not support `secure-delete`. With the view, `rebuild` and
  `integrity-check` work, and a test runs the latter after every kind of write.
- **Consequence:** other tools can read every table of a store, but not that view or its index content.

### The store knows which analysis wrote its index

- **Decision:** `meta` holds a fingerprint of the text analysis: a version number, the versions of the Unicode tables of
  Rust and of `unicode-normalization`, and a hash of the stems of some words in every language. Every write compares it
  and builds the index again when it differs.
- **Alternatives:** only the version number of the schema.
- **Reason:** an entry can only be removed by repeating it exactly. Two builds with different tables on one file would
  damage the index without a sign.
- **Consequence:** two such builds that write to one store in turns build the index each time. That is slow for a large
  store, but correct. A change to the analysis needs a new version number and no migration.

### The tokenizer has extra token characters

- **Decision:** `unicode61 remove_diacritics 2 tokenchars '_-./\:@#+~$%=&'`.
- **Alternatives:** plain `unicode61`; two FTS tables, one of them with another tokenizer.
- **Reason:** plain `unicode61` splits `parse_config` into two tokens, in the column `exact` too, and FTS5 has one
  tokenizer for all columns of a table. The other columns only ever receive clean words, so the characters have no
  effect there.

### Accents are removed before stemming

- **Decision:** text is folded in Rust (NFKD, lowercase, accents of Latin and Greek letters removed, NFC), then stemmed.
- **Alternatives:** leave accents to the tokenizer, after stemming.
- **Reason:** the stemmer would see `café` and `cafe` as different words and could give them stems that do not match.
  The price is that a few suffix rules with accents, mostly French ones, do not apply. Marks of other scripts are kept,
  because they change the letter.

### Short stems match whole words

- **Decision:** a stem is a prefix only from six characters on (`Tuning::min_prefix_chars`).
- **Alternatives:** every stem is a prefix; none is.
- **Reason:** `car` as a prefix also finds `carbon`. Inflected forms are found anyway, because the index has stems.

### Longer words count half

- **Decision:** a passage that has only a longer word with the stem at its start, and not the stem itself, gets half the
  score and half the evidence (`Tuning::prefix_weight`). `Tuning::min_prefix_chars` can be `None`, which turns prefixes
  off.
- **Alternatives:** full weight, or no prefixes at all.
- **Reason:** "retries" also finds "retrieval". On LongMemEval and LoCoMo prefixes without a discount cost about 0.01 of
  nDCG@10. The fixtures show no difference between any two weights below 1.

### BM25 is evaluated in Rust

- **Decision:** each term is searched on its own. The weighted number of matches is worked out from the score of
  `bm25()`, the length from `passages_fts_docsize`, and the formula is evaluated with our own inverse document
  frequency, `k1` and `b`.
- **Alternatives:** one query with `OR` and the score of FTS5.
- **Reason:** the inverse document frequency of FTS5 is zero for a word that occurs in half of the passages, so a store
  with three notes would find nothing. Its `k1` and `b` are compiled in and could not be tuned. Going term by term gives
  the document frequency and tells which terms a passage has, which the evidence needs.

### Evidence is a share of the query and not a BM25 score

- **Decision:** the gate looks at which terms of the query a passage contains, weighted by their inverse document
  frequency and relative to the six heaviest terms of the query. The formula is in `design.md`.
- **Alternatives:** a relative BM25 score, which is the BM25 score divided by the weight of a word that occurs once; the
  same without the normalisation by length; the share of all terms of the query.
- **Reason:** a relative BM25 score fails in ordinary stores. Among a thousand short chat turns a note of 800 characters
  with a unique word scored 0.09 of the 0.5 it needed, because its length counted against it. A word in 0.5% of the
  passages passed in a store of 10,000 passages and failed in one of 50,000, because the weight of the rarest word grows
  with the store. Leaving out the length solves the first problem only. The share of all terms would reject a pasted
  page of which a passage matches three rare words.
- **Values** on the fixtures (recall@5 / first hit / share of unanswerable questions without a hit). "Untuned" and
  "tuned" are the constants before and after the tuning in `benchmarks.md`, which has the evidence for the defaults.

  | Corpus and mode | Relative BM25 score | Evidence, untuned | Evidence, tuned |
  |---|---|---|---|
  | main, ask | 0.900 / 0.750 / 0.333 | 0.900 / 0.750 / 0.400 | 0.925 / 0.750 / 0.333 |
  | main, inject | 0.500 / 0.463 / 1.000 | 0.688 / 0.650 / 1.000 | 0.487 / 0.487 / 1.000 |
  | long notes among short turns, ask | 0.409 / 0.318 / 0.750 | 1.000 / 0.864 / 0.500 | 1.000 / 0.864 / 0.500 |
  | long notes among short turns, inject | 0.000 / 0.000 / 1.000 | 0.545 / 0.545 / 1.000 | 0.773 / 0.773 / 1.000 |

  The second corpus has 8 unanswerable questions, so one of them is 0.125.
- **The trade in the ask gate:** at 0.35 the main corpus leaves 97% of the unanswerable questions without a hit and
  finds 83% of the others instead of 93%. An agent that asked can judge a poor hit but not a missing one, so the default
  is lenient. A caller who wants the other end sets `Query::min_evidence`.

### Queries of nothing but common words

- **Decision:** the denominator of the evidence is at least the weight of a term in a quarter of the passages. When even
  a passage with every term could not pass the gate, the terms are not searched at all.
- **Alternatives:** search them anyway and let the gate drop every hit.
- **Reason:** a word in 95% of the passages selects nothing, and reading 190,000 matches to find that out takes most of
  the time of such a query.

### The work of a search is bounded

- **Decision:** terms are scored from the rarest on until their matches add up to 200,000 (`Tuning::max_matches`). Each
  further term only adds its weight to the passages that have one of these, as if mentioned once.
- **Alternatives:** score every match; stop at the limit and leave out the terms that remain.
- **Reason:** scoring a match costs several times as much as listing it. Evidence stays exact, only the order loses the
  difference between one mention and several of a common word.
- **Measured** with 200,000 passages: a question of five words that are each in 84% of them takes 152 ms instead of 274
  ms.

### Document frequencies come from `count(*)`, not from `fts5vocab`

- **Decision:** the number of passages with a term comes from counting the matches of a query for it.
- **Alternatives:** the table `fts5vocab`, which FTS5 offers for such numbers.
- **Reason:** `fts5vocab` counts per token. Adding up the tokens under a prefix counts a passage twice when it has two
  of them, and phrases are not covered. It also reads the same lists, because FTS5 does not store the frequency. A count
  stops as soon as the term is known to be common.

### A filter is resolved once

- **Decision:** the sources a filter lets through are read into a set before the search, and for conversations that lie
  only partly in a time window the passages of the turns inside it. Every match and every vector comes with its source.
- **Alternatives:** load each candidate and look whether the filter lets it through.
- **Reason:** a filter for 0.1% of the sources rejects nearly every candidate, and looking costs a query each. With
  200,000 passages a common term with such a filter takes 100 ms, and 303 ms when each candidate is loaded; a dense
  search over 100,000 vectors takes 0.5 ms instead of 160 ms.

### A vector alone is not enough by default

- **Decision:** `Tuning::ask_similarity` and `inject_similarity` are `None`. Without a value there or in
  `Query::min_similarity`, the dense channel changes the order of what words and the graph found and adds nothing.
- **Alternatives:** a fixed cosine, for example 0.35 for asking and 0.6 for injection; a threshold from the distribution
  of the similarities in the store, such as the mean and three standard deviations.
- **Reason:** with common models two unrelated texts have a cosine above 0.35, sometimes above 0.6, so a fixed value
  lets everything through. A distribution tells which passage stands out, and some passage always does: the nearest
  neighbour of a question about something the store has never heard of is as far from the mean as that of any other. It
  would also mean nothing in a store of ten passages. A caller who knows the model can measure what unrelated texts
  have.

### A name does not bring everything known about it

- **Decision:** a fact counts in the graph channel when the query names more of it than one entity: the entity at its
  other end, or a word of the relation or the object. Facts are ordered by how much of them the query names, then by
  strength. The channel weighs 0.5 in the fusion, so a passage that only the graph finds comes behind those with the
  words of the query, and one that both find rises. Entities come after the passages, unless the query is nothing but
  names; then every fact counts and the entity comes first.
- **Alternatives:** the strongest facts of every entity named, whatever else the query says; entities in a list of their
  own.
- **Reason:** a question names a person because it is about something that person did. On LoCoMo, where every turn is a
  fact of its speaker, the strongest facts put arbitrary turns of the speaker in front and lose 0.17 of nDCG@10 against
  the same search without the graph. A list of its own would make every caller deal with two results; whoever wants the
  facts themselves has `link` and `neighbors`.
- **Measured** on the main corpus with 17 facts for 17 questions, and one more fact for each of 42 turns that says who
  wrote it: recall@5 of these questions rises from 0.529 to 1.000 with the channel. The 80 questions that need no fact
  keep 0.900 and 0.750; with the strongest facts of every entity they fall to 0.887 and 0.725. A test compares the
  search with and without the channel.

### The author of a turn is searched

- **Decision:** the index has a column `author`, with the weight 1. A term of the query that is part of the name of a
  turn's author does not count in the evidence of that turn, and a turn that matches in nothing else is not a candidate.
- **Alternatives:** the author in the column `heading`; the role as well.
- **Reason:** "what did Tess say about retries" should prefer her turns, but her name alone must not return all of them.
  The role is `user` or `assistant` nearly everywhere and says nothing.

### Small stores are scored as if they had 100 passages

- **Decision:** `Tuning::min_collection` is 100. It applies to the inverse document frequency and to the rule that drops
  terms in more than a quarter of the passages.
- **Alternatives:** the real number of passages in stores of every size.
- **Reason:** in a store with four passages, a word that occurs in two of them is not a common word.

### Edges have no separate "first seen"

- **Decision:** an edge has `valid_from` and `last_seen`.
- **Alternatives:** a third time for the first observation.
- **Reason:** `valid_from` is the time of the first observation for states and events alike, so the two would always be
  equal.

## Details

Smaller choices.

### References

- **Numbers are never reused.** `#<n>` is a number given once, not a position. Replacing a document keeps the numbers of
  unchanged passages. A new source starts above the highest number of any deleted source, so a deleted id that comes
  back cannot revive an old reference, and the store does not have to remember which ids were deleted. In a store
  without deletions the first passage of a document is `#0`, after one it can be any number.
- **Entities are different.** Their ids come from the caller. A merged id leads to the entity that was kept, and a
  deleted one can be given again. Making them unique would take the choice of the id away from the caller.
- **Ids are unique across documents and conversations**, because `delete_source` and `source` take only an id.

### Documents

- **Passages cover the text without gaps.** Joining them gives the document back, so text is stored once. A heading is
  part of its passage and, as a path, also in the column `heading`.
- **Boundaries come from the content.** Every possible boundary has a hash of the block behind it. From the lowest hash
  to the highest, each becomes a split if the stretch it lies in is longer than 900 characters and at least 400 remain
  on both sides. Headings come first and need only 200 on both sides; sentences and words are used only where a stretch
  is longer than 1300 without them. Packing blocks from the start until a passage is full moves every boundary after an
  insertion: one paragraph at the top of a note without headings then replaces all ten passages, with their vectors and
  facts. Matching the new text against the stored passages would change even less, but then the passages of a text would
  depend on its history, and two stores with the same text would differ.
- **What an edit changes:** in 600 random edits of long texts 1.3 passages were new on average, and 4 at most. More is
  possible, but the probability falls quickly, because each further change needs another boundary with a higher hash
  next to the last one. The price is size: with paragraphs of 281 characters a passage has 602 on average instead of the
  843 that packing gives.
- **A section under 200 characters** shares a passage with a neighbour, and a heading is never separated from what
  follows it as long as there is another place to split. The heading of a passage is the one above most of it.
- **Passage sizes belong to the store**, because they decide which references a text gets. `Options` sets them when the
  file is created, `set_passage_sizes` changes them for what is stored afterwards.
- **Replacing a document removes facts found in passages that are gone.** The alternative, to attach them to the whole
  document, would keep facts whose evidence no longer exists. `Stored::observations_removed` reports it.
- **`put_documents`** stores many in one transaction. Batches of 1,000 took 0.91 s for 20,000 documents, single calls
  2.74 s.
- **A text has at most 16 MiB**, and so have titles, values and JSON. An import reads lines of up to 128 MiB, so
  whatever was stored can be imported, and a file without line breaks does not fill the memory.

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
- **A weight is at most 1e12**, so that sums stay finite and can be written as JSON.
- **The same observation counts once.** Same means subject, relation, object, time, weight and source.
- **A state that comes back** gets a second edge, so its history shows both periods. Observations may arrive in any
  order.
- **Names that are also stop words**, such as Will, are linked only when written exactly like the name.
- **`delete_entity`** exists because forgetting a person needs it.

### Search

- **Equal scores share a rank** in the fusion. Otherwise the order of insertion would decide between equal passages, and
  recency could not.
- **Recency** has a weight of 0.05. It decides between equals and between hits further down. It never adds a hit, except
  those requested with `Query::recent`.
- **`per_source` counts passages.** Neighbouring passages of a document and pieces of one turn become one hit. Different
  turns are never merged, because they have different authors.
- **Entity hits** show the facts the query is about. With a filter, only facts whose observations pass it are shown.
- **A merged hit that does not fit loses its weakest passages first.** Cutting the merged text from its end could remove
  the passage that was found and keep its neighbour.
- **A cut hit is the last one.** It is cut from its end, wherever the words of the query are. If not even one sentence
  fits it is left out, unless it is the only hit.

### Storage

- **One writing connection behind a lock and up to eight idle read connections.** Readers never wait for the writer.
- **The index is updated by the code, not by triggers.** The title belongs to the entry of every passage, and an entry
  can only be removed while the rows it was made from are unchanged.
- **All vectors are kept in memory** after the first search that uses them, in blocks of 4096. Later searches read only
  what was added. A replaced vector goes into its old place. A removed one stays until a quarter of them are gone,
  because its passage is never returned; then the memory is compacted without reading the others again. The scan uses
  scoped threads instead of a thread pool. Every search holds the score of every vector for a moment, 24 bytes each,
  because the limit for each source can need any number of them.
- **A vector of zeros** marks a passage a model has nothing to say about. It is stored, is no longer listed as pending
  and is never found.
- **The model is forgotten with the last vector**, so that another one can be used without `clear_vectors`.
- **`application_id`** marks the file, so the database of another program is refused and not changed.
- **Replacing a document** overwrites the old text in the database file, but the write-ahead log is only emptied by a
  deletion, by SQLite's own checkpoints or when the store is closed.
- **The log is cut back to 16 MiB** after it was moved into the database, so that a large import does not leave a large
  file.
- **Timestamps cannot be outside the years 0 to 9999**, which is what RFC 3339 can express.

### Redaction

- The default replaces formats that are secrets wherever they occur, and values of 16 characters or more with a digit
  after names such as `api_key` or `client_secret`. It does not look for words like `password:`, because what follows is
  too often ordinary text. The documentation of `Redaction::Default` lists everything that is covered.
- Prefixes of keys count in the middle of a word too, as in `OPENAI_sk-…`. Where that could hit ordinary words, the
  match needs a digit.
- A private key block needs key material. The bare line `-----BEGIN … KEY-----` in a sentence stays, and so does the
  text after it.
- A hook that returns an error rejects the write.
- Ids, collections, roles, authors, relation names and the keys of JSON objects are not redacted. They are keys, and
  changing them would break references or merge two of them.

### Compatibility

- **Input types are not `#[non_exhaustive]`**, because that would forbid `..Query::new("text")`, which callers use. The
  rule is documented instead: a literal has to end that way. Constructors and a method for each field make literals
  unnecessary.
- **`Tuning` is `#[non_exhaustive]`** and experimental.
- **The export has its own record types.** A test compares an export byte by byte with a file that never changes.

## Tuning

The procedure, every value tried and the results are in `benchmarks.md`. These are the choices it does not make by
itself.

### The cap per source stays below the limit

- **Decision:** `Query::DEFAULT_PER_SOURCE` is 8, with a limit of 10.
- **Alternatives:** 2, which keeps more sources apart; 10, which found a little more evidence in one of the tuning runs.
- **Reason:** the evidence for a question is often in several turns of one conversation, and a cap of 2 loses a tenth of
  it. With a cap as high as the limit one long document could fill the whole result. The benchmarks have no documents
  and would not show that.

### Values the fixtures cannot confirm

- `per_source` and the `k` of the fusion come from two conversational benchmarks only. On the fixtures, which have
  documents, the untuned values (2 and 60) and the tuned ones (8 and 5) give the same numbers. They are the first to
  check again when a benchmark with many documents is added.

### Injection has a stricter rule than asking

- **Decision:** of the gates that return nothing for at least 95% of the questions a corpus knows nothing about, on
  every corpus, the one that finds most.
- **Alternative:** the best mean of questions found and questions kept out. It gives a gate of 0.45, finds far more, and
  brings up something for a third of the unrelated questions of LongMemEval.
- **Reason:** nobody asked for the text, so a wrong one costs more than a missing one.
- **Limit:** questions that are nearly about something in the store get through at any gate.

### `evidence_terms` is at most 6

- **Decision:** the grid of the tuning ends at 6, which is also the default.
- **Alternatives:** 7 and 8.
- **Reason:** more terms separated questions slightly better, up to the 8 that were tried. But then three rare words of
  a pasted page would no longer be enough, and neither benchmark has pasted pages.

### `common_term_share` is at most 0.4

- **Decision:** the grid of the tuning ends at 0.4. The default is 0.25.
- **Alternatives:** 1, which keeps all terms.
- **Reason:** the constant does two things: it drops common terms, and it is the floor of the evidence. Keeping all
  terms improved the order a little, but a word in most passages would then count as full evidence.
