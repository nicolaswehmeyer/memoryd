# Decisions

The choices behind memoryd that have alternatives, and the reasons for the unusual ones. Each entry has the decision,
the alternatives and the reason. The measurements are from the corpora in `tests/fixtures` or from generated text on one
Mac with 30 cores. The fixtures are small and were written for this library: they catch mistakes, they do not
prove quality. That is what the public benchmarks are for.

Where an entry has numbers of LongMemEval and LoCoMo, they are from the development halves, on which the choice was
made. Four numbers in a row are: all evidence sessions among the first five, share of the evidence turns among the first
ten, nDCG@10 of turns, and share of the evidence in 4000 characters. "With vectors" means those of `bge-small-en-v1.5`.
Numbers that explain a choice compare it with the search as it was then, so they are not all of the same version.

## The library and its storage

### Opening an item is `open_item`

- **Decision:** `Store::open(path, options)` opens a store, `store.open_item(&reference)` opens an item.
- **Alternatives:** the name `open` for both, which Rust does not allow on one type; another name for the constructor.
- **Reason:** a constructor called `open` is what Rust developers expect for a file.

### Vectors are plain data, and a model is an argument

- **Decision:** `put_vectors(model, &[PassageVector])`, `pending_vectors(limit)` and `Query::vector` take and give
  numbers. On top of them, `embed_pending(&embedder)` runs a model of the caller behind the trait `Embedder`. The
  library has no model and never calls one by itself. A `PassageVector` has a reference, the piece of a long turn, and
  the numbers.
- **Alternatives:** a model in `Options` that is called while writing and searching; a pair of a reference and a slice.
- **Reason:** a model behind every write would make a write as slow and as unreliable as the model, inside a
  transaction. `embed_pending` runs it outside of any, and what was done before a failure stays. A pair cannot say which
  piece of a long turn a vector belongs to.

### The author is part of what is embedded

- **Decision:** `PendingVector::text_to_embed` puts the author in front of a turn, as in `Mira: I moved last week`, and
  title and headings above a passage of a document.
- **Alternatives:** the bare text, which is what `pending_vectors` gave out before.
- **Reason:** questions name people and turns say "I". With vectors alone, LoCoMo rises from 0.657 / 0.411 / 0.269 /
  0.598 to 0.716 / 0.593 / 0.427 / 0.742. LongMemEval has no names and stays the same.

### `import` takes options

- **Decision:** `Store::import(path, reader, options)`.
- **Alternatives:** an import without options, which always uses the default redaction.
- **Reason:** the redaction also runs during an import, so the caller needs a way to choose it.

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

### A store is closed through a shared reference

- **Decision:** `Store::close(&self)` lets no new call begin, waits for the running ones, and closes the connections.
  Later calls fail with `Error::Closed`. Closing again does nothing.
- **What is waited for:** whole public calls, not single transactions. A call that began before the close ends with its
  real result, even when its redaction hook or its model is slow. One that is refused has changed nothing.
- **Alternatives:** `close(self)`, as before; waiting for the transaction that is running, which reports a call as
  failed that has already changed something.
- **Reason:** a store is shared between threads, and in Node.js and Python nobody can prove that a handle is the last
  one. Each binding had its own code to wait for running calls.
- **Hooks:** a hook can go on calling the store while a close is waiting. When it
  closes the store it gets `Error::CloseInCall`, because the close would wait for the hook. This is known per thread: a
  hook that waits for another thread to close the store waits forever.
- **Consequence:** a deletion whose write-ahead log cannot be emptied, for whatever reason, reports `purged: false`. The
  deletion has happened, so an error would be wrong. `purge` reports the reason.

### A hook can call the store that has called it

- **Decision:** a redaction hook, an embedder and a reranker can read from the store and write to it, in every call that
  uses them. The one thing they cannot do is close it (`Error::CloseInCall`).
- **How:** no hook runs while the store holds its write lock. A write checks and redacts everything first and then
  begins its transaction. `embed_pending` holds nothing while the model runs. A reranker runs while the search is
  reading, which stops no writer; what it writes is not part of that search.
- **What the hook sees:** the store without the write it is called for, which has not begun. When what it stores itself
  conflicts with that write, the later one, which is the outer one, counts.
- **`import`** redacts line by line within its transaction, so that an export of any size needs little memory. The store
  does not exist for others until the import is done. A hook that has opened the same file on its own can read it and
  gets `Error::Busy` when it writes.
- **The caller's part:** a hook that writes text is called again for that text and has to end the recursion itself. A
  hook that waits for another thread which waits for the hook waits forever.
- **Alternatives:** refuse writes from a hook with an error; redact inside the transaction, where such a write would
  wait for itself.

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

  The second corpus has 8 unanswerable questions, so one of them is 0.125. With everything that has changed in the order
  since, the four rows are 0.925 / 0.738 / 0.333, 0.475 / 0.475 / 1.000, 1.000 / 0.909 / 0.500 and 0.773 / 0.773 /
  1.000.
- **The trade in the ask gate:** at 0.35 the main corpus leaves 97% of the unanswerable questions without a hit and
  finds 83% of the others instead of 93%. An agent that asked can judge a poor hit but not a missing one, so the default
  is lenient. A caller who wants the other end sets `Query::min_evidence`.

### Common words order, but are no evidence

- **Decision:** a term in more than a quarter of the passages is no evidence while a rarer one remains. It still counts
  for the order while it has at most 2,000 matches (`Tuning::common_matches`), and is dropped beyond that. When a query
  has nothing but common terms, the denominator of the evidence is at least the weight of a term in a quarter of the
  passages, and terms with which no passage could pass the gate are not searched at all.
- **Alternatives:** drop common terms always, as before; never drop them.
- **Reason:** in a small store they cost nothing and help a little: LoCoMo without vectors 0.778 / 0.638 / 0.501 / 0.690
  without them and 0.786 / 0.644 / 0.509 / 0.695 with them, LongMemEval the same. In a large store a word in 95% of the
  passages selects nothing, and reading 190,000 matches to find that out takes most of the time of such a query.

### The work of a search is bounded

- **Decision:** terms are scored from the rarest on until their matches add up to 200,000 (`Tuning::max_matches`). Each
  further term only adds its weight to the passages that have one of these, as if mentioned once.
- **Alternatives:** score every match; stop at the limit and leave out the terms that remain.
- **Reason:** scoring a match costs several times as much as listing it. Evidence stays exact, only the order loses the
  difference between one mention and several of a common word.
- **Measured** with 200,000 passages: a question of five words that are each in 84% of them takes 152 ms instead of 274
  ms.

### A long turn is scored as a whole

- **Decision:** the best passages by words are scored again. One that is a piece of a long turn gets the BM25 score of
  the whole turn, with the words of all pieces and their length. The pieces keep their order among themselves, and those
  with words of the query are returned.
- **Alternatives:** the score of the best piece, as before; whole turns as passages.
- **Reason:** the best of many pieces is often good by chance, so long turns came first too often. That was the reason
  why a plain BM25 over whole turns was ahead of memoryd on LongMemEval. Storing whole turns fixes the order and returns
  too much text.
- **Measured** on LongMemEval without vectors, with the length prior below: best piece 0.806 / 0.787 / 0.619 / 0.689,
  whole turns as passages, without the prior, 0.819 / 0.797 / 0.630 / 0.646, scored as a whole and returned in pieces
  0.806 / 0.818 / 0.674 / 0.726. LoCoMo has no long turns.
- **Not adopted:** counting the length of a long turn as 1.25 or 1.5 times what it is. It gives 0.814 / 0.842 / 0.704 /
  0.794 at 1.5, more than anything else without vectors. But only LongMemEval supports it, where the evidence is mostly
  in short messages of the user among long answers of an assistant. That is a property of the dataset.

### The answer is found beside its question

- **Decision:** the turns before and after a hit get a share of its score, `0.5 * 200 / (200 + characters of the turn)`,
  once and from the better hit (`Channel::Neighbours`). In `Mode::Ask` a turn that nothing else found becomes a hit this
  way. In `Mode::Inject`, and with a threshold in the query, the share only changes the order.
- **Alternatives:** none; a share of the score by words only and only for turns that have a word themselves; the same
  share for turns of every length; only the turn after a hit; shares of 0.3 and 0.7; embedding a short turn together
  with the one before it.
- **Reason:** "How did the crew react to the new timetable?" can be answered by "With a shrug.", which shares no word
  with the question and names nobody. Many questions of LoCoMo that a system with memories written by a model answered
  and memoryd did not are of this kind. A long turn stands for itself, and giving it the same share puts the long
  answers of an assistant in front of what the user said.
- **Measured**, without and with it: LoCoMo by words 0.799 / 0.658 / 0.526 / 0.712 and 0.801 / 0.674 / 0.525 / 0.758,
  with vectors 0.813 / 0.689 / 0.548 / 0.805 and 0.828 / 0.730 / 0.556 / 0.826. LongMemEval by words 0.840 / 0.813 /
  0.677 / 0.727 and 0.831 / 0.832 / 0.700 / 0.783, with vectors 0.911 / 0.863 / 0.706 / 0.795 and 0.920 / 0.872 / 0.724
  / 0.841. For the single-hop questions of LoCoMo with vectors, 4000 characters hold 0.903 of the evidence instead of
  0.866. The same share for every length loses 0.034 of nDCG@10 on LongMemEval with vectors.
- **Embedding the pair** instead of the short turn alone adds 0.010 in 4000 characters on LoCoMo on top of this, and
  takes 0.013 of the sessions and 0.010 on LongMemEval. The vector of a turn would also depend on the one before it,
  which can be deleted. Not adopted.
- **What this does not solve:** a turn that says "she" or "that trip" and has nothing near it that names them. Finding
  out who is meant takes a model.

### Times such as `last week` are resolved

- **Decision:** a turn that means days without naming them gets their dates as words in the index, and `render` shows
  them. They are counted from the time of the turn, in the ten languages. The text is stored as it was said. The same
  rules read the question.
- **Alternatives:** none; the dates in the vector as well; the day of every turn in the index.
- **Reason:** "What did Mira do to the hull in May 2026?" shares nothing with "repainted it last week" said on 20 May
  2026, and a model that answers has to work the date out.
- **Measured** on LoCoMo without vectors and without neighbours: 0.786 / 0.647 / 0.517 / 0.698 before and 0.799 / 0.658
  / 0.526 / 0.712 with it, for its temporal questions 0.783 and 0.812 of the evidence among the first ten. LongMemEval
  does not change beyond 0.006. With the dates in the vector as well, LoCoMo loses 0.007 of the evidence among the first
  ten. The day of every turn in the index helps the words on LoCoMo by 0.003 and costs LongMemEval 0.005 to 0.014.
- **Never a wrong date in silence:** what can mean two things gets none, such as `next Friday` said on a Monday or `last
  Monday` said on a Wednesday. `Last week` gets everything from the Monday of the week before until yesterday, because
  people mean either, and `two weeks ago` a week. Documents get none, because nobody knows when a sentence in them was
  written. A quotation of somebody else, or a film called Yesterday, is read like the rest.

### One text for a prompt

- **Decision:** `Store::context` and `Store::render` write hits as text: by conversation and day, the oldest first, with
  speakers and resolved dates, inside a budget that counts everything. The MCP server uses it.
- **Alternatives:** leave it to the caller; the order of the ranking.
- **Reason:** every caller needs it, and what is left out costs answers: a turn without its day cannot say when
  something happened. The ranking decides what is in the text; for reading, the order of time is the one in which it
  makes sense.
- **Measured:** headings, speakers and dates take the place of some text. With vectors, 4000 characters then hold 0.830
  of the evidence of LoCoMo and 0.831 of that of LongMemEval, instead of 0.844 and 0.841 for the bare texts, and of
  0.837 and 0.835 with a date and a name in front of every hit.

### Lengths are compared with twenty words added

- **Decision:** the `b` of BM25 is the average length of a passage, divided by that length and 20 more words
  (`Tuning::length_prior`). It is 0.6 in a store of messages of 30 words and 0.9 in one with passages of 150.
- **Alternatives:** a fixed `b`; 10, 30 or 40 words.
- **Reason:** LongMemEval, with long turns, prefers a `b` of 1 and LoCoMo, with short ones, one of 0.4, so any fixed
  value is a compromise. That a message has five words instead of ten says nothing; that a passage has 200 instead of
  100 does.

### The channels are merged by a weighted sum

- **Decision:** `Fusion::weighted()` with the weight 1 for words and for vectors is the default. BM25 is taken relative
  to the best passage. A similarity is taken as its distance to the mean of all that were compared, relative to the
  nearest one.
- **Alternatives:** reciprocal rank fusion with different `k` and weights, which is still there as `Fusion::rrf()`;
  other ways to bring the scores to one scale, such as the lowest of the candidates as zero, standard deviations, or
  BM25 relative to the best possible score; looking up the similarity of what only words found, and the other way round.
- **Reason:** the order alone does not say by how much the first is better than the second. Relative scores do, and do
  not depend on the scale of the model.
- **Measured** with vectors, weighted sum and then RRF with `k = 5` and equal weights: LongMemEval 0.920 / 0.872 / 0.724
  / 0.841 and 0.903 / 0.879 / 0.707 / 0.816, LoCoMo 0.821 / 0.756 / 0.606 / 0.844 and 0.809 / 0.753 / 0.588 / 0.853. The
  weighted sum is better at putting evidence first and at finding every session. **RRF brings back slightly more in 4000
  characters on LoCoMo** and less on LongMemEval, so it is worth a try for stores of short messages where the order does
  not matter. `k = 60` was behind `k = 5` in nDCG@10 on both with equal weights.
- **On documents** the choice makes little difference. Of the 59 questions of the main corpus that a document answers,
  58 are found among the first five and 54 in first place with the weighted sum, 58 and 53 with RRF. Of 20 questions
  about short memories, 18 and 15 are answered in first place. Without vectors both give the same.
- None of the other ways to scale was better on both benchmarks, and looking up the missing scores changed nothing
  beyond noise.

### A time in the question is a preference

- **Decision:** days, months and years that the query names, and times such as `last month` or `two weeks ago`, raise
  what is from then (`Channel::Dates`, weight 0.3). The preference fades within some weeks after the time, and what is
  from before gets none. A fixed set of rules reads them, without a model.
- **Alternatives:** none; a filter, which loses everything told at another time; weights from 0.1 to 0.5.
- **Reason:** 13% of the questions of LoCoMo and 9% of those of LongMemEval name a time, and people tell things on the
  day they happen or a little later.
- **Measured** with vectors on the 101 questions of LoCoMo that name a time: 0.780 / 0.661 / 0.475 / 0.741 without and
  0.870 / 0.736 / 0.535 / 0.841 with it. The 21 of LongMemEval do not change beyond one question. 0.5 gains more on
  LoCoMo and loses a session on LongMemEval.

### No second search

- **Decision:** a search looks once.
- **Alternatives:** a second search with the rarest words of the first hits, or with a vector moved towards them, merged
  with the first one, as in relevance feedback.
- **Reason:** it was tried for questions that need several pieces and does not pay. Without vectors the best variant
  changes LoCoMo from 0.643 to 0.654 and LongMemEval from 0.812 to 0.810 in the evidence among the first ten. With
  vectors no variant changes either by more than 0.005, or the questions that need several pieces by more than 0.01. It
  doubles the time.

### Compounds are found by their parts

- **Decision:** in a store with Danish, Dutch, German, Norwegian or Swedish a word of four letters or more also finds
  compounds that start or end with it, `Miete` and `Vertrag` the `Mietvertrag`, if the other part is a word too: one
  that occurs somewhere in the store, or in the query. A compound of the query is also found as two whole words in one
  passage, `Zahnkrone` as the `Krone` of a `Zahn`. That counts 0.7 of the word itself (`Tuning::part_weight`), just
  below the strict gate, so a part alone brings nothing up that nobody asked for.
- **How:** words of nine letters or more have entries of their own in the index, one from the start on and one from the
  end on, which turns the search for an end into one for a start. Which of the longer words are compounds is decided
  while searching, so an entry never depends on other text. Stop words are no parts, so there is no `nehmen` in
  `Unternehmen`. Only passages in one of these languages have such entries, which their stop words tell, so English
  words are never taken apart, in a store with both languages neither.
- **Looking up the other part** is what takes time: a common noun is part of hundreds of compounds, and one lookup in
  the text index takes 12 µs. So a store with such a language has a table `words`, in which many are looked up at once,
  for a hundredth of that. It leaves out long words that end with another word of the table, because nearly every one of
  them is a compound that is written once and asked for never; the few that matter are looked up in the index. A word
  that no passage has any more goes from the table in the same transaction.
- **Cost:** with 100,000 turns of prose three nouns take 3.7 ms at the median, 4.2 in version 0.1.0, which had no
  compounds. Storing them takes 1.6 times as long and the file is 11% larger. In text with a compound in every fourth
  place it is 2.3 times and 44%. [benchmarks.md](benchmarks.md#version-02) has the tables. A store without such a
  language has no cost.
- **Alternatives:** every longer word that starts or ends like the one asked for. Of the pairs in
  `crates/memoryd/tests/languages.rs`, a word and an unrelated sentence such as `Tisch` and `automatisch`, nearly all
  matched. To decide once for each new word what it is made of and to keep that: whether a part is a word changes with
  every other text, and stems do not say which words they came from. To keep all words in the table: writing hundreds of
  thousands of compounds at random places took three times as long as everything else. A dictionary for each language,
  which costs megabytes and does not know names. An index of all pieces of three letters, which finds what is in the
  middle of a word too and is much larger.
- **Limits:** a text with `Feier` and `Abend` is found by `Feierabend`, and one with `Zeit` and `Schrift` by
  `Zeitschrift`. Nothing but meaning tells these from `Zahnkrone`. And a compound is not found by its parts while its
  other part occurs nowhere on its own, which is common in a small store. Of the longer words on each side of a word the
  first 500 in the alphabet are looked at.
- **Measured** on the 70 answerable German questions by words, first / among the first five / unasked: 0.671 / 0.786 /
  0.214 without it and 0.771 / 0.843 / 0.257 with it, which `languages.txt` in the results has. With every longer word
  it was 0.814 / 0.900 / 0.300, measured once and not recorded. Other languages are not affected.

### A short passage needs less to be injected

- **Decision:** `Mode::Inject` wants an evidence of 0.75, or 0.6 from a passage of at most 60 words with at least two
  terms of the query (`Tuning::inject_gate_short`, `Tuning::short_passage`).
- **Alternatives:** a gate for each language; 0.6 or 0.67 for all passages; 40, 90 and 120 words.
- **Reason:** search by words brought up almost nothing in German, Spanish and French, and a lower gate for these
  languages looked like the answer. But the same gate separates well in English wherever texts are short. A long text
  has some of the words of any question by chance, a short one hardly. So the length decides and not the language.
- **Measured** without vectors, some evidence brought back / unrelated questions left alone. `inject-gates.txt` in the
  results has more alternatives:

  | | LongMemEval | LoCoMo |
  |---|---|---|
  | 0.75 for all | 0.367 / 0.983 | 0.243 / 1.000 |
  | 0.6 up to 60 words | 0.456 / 0.962 | 0.333 / 0.994 |
  | 0.6 up to 90 words | 0.506 / 0.945 | 0.350 / 0.994 |
  | 0.6 and two terms for all | 0.519 / 0.865 | 0.328 / 0.994 |

  With all changes of version 0.2 together, the share of the questions answered unasked by words rises from 0.086 to
  0.257 in German, 0.150 to 0.600 in Spanish and 0.150 to 0.500 in French. None of the 50 unanswerable ones brings
  anything up, before or after.

### Limit and budget

- **Decision:** `Query::budget` and `Query::limit` are optional. Without a limit there are as many hits as fit into the
  budget, without a budget ten, and no hit is cut then. A limit above 10,000 is an error, and the number of candidates
  follows the limit. The budget is spent in the order of the ranking.
- **Alternatives:** a default limit of ten, as before; to add neighbours of hits until the budget is full.
- **Reason:** ten short turns have 1,400 characters, so a caller who gave 4,000 got a third of it. LoCoMo without
  vectors has 0.614 of the evidence in a default call with the old search and 0.698 now, with vectors 0.805. A passage
  that continues an earlier hit was added to it at once, before better finds of other sources; now it waits for its
  turn. With small budgets that matters most: with vectors, 1,000 characters hold 0.568 of the evidence instead of 0.505
  on LongMemEval, together with the better order.

### A reranker is a hook and an option

- **Decision:** `Store::search_reranked` takes a model of the caller behind the trait `Reranker`. It gets the first
  passages that passed the gate, and its scores alone decide their order. The command line tool has one in the feature
  `models`, `ms-marco-MiniLM-L6-v2` with eight-bit weights, and uses it with `--rerank` on the first 50.
- **Alternatives:** the reranker in `Options`; a mix of its score with the one of the fusion, which had a lower nDCG@10
  at every weight and depth tried; larger models.
- **Reason:** it is the largest gain there is for the order, at a cost that depends on the machine. So the caller
  decides.
- **Measured** with vectors, and the time of a search on this machine while other work was running:

  | passages read | LongMemEval | LoCoMo | median time, long and short turns |
  |---:|---|---|---:|
  | 0 | 0.920 / 0.872 / 0.724 / 0.841 | 0.821 / 0.756 / 0.606 / 0.844 | 0.7 ms |
  | 20 | 0.928 / 0.888 / 0.730 / 0.813 | 0.819 / 0.770 / 0.649 / 0.845 | 34 and 12 ms |
  | 50 | 0.937 / 0.898 / 0.736 / 0.822 | 0.817 / 0.761 / 0.644 / 0.848 | 54 and 22 ms |

  The histories of the benchmarks often have fewer than 50 short passages to read. Fifty passages of documentation, a
  thousand characters each, take 140 to 180 ms in the MCP server, and about as long in a new process, which reads the
  model first.

  The gain is mostly in what comes first. In 4000 characters LongMemEval loses a little, because an answer without its
  question looks poor to a reranker. `bge-reranker-v2-m3`, about 25 times as large, was tried before the neighbours were
  added: 0.844 / 0.799 / 0.690 / 0.836 on LoCoMo, and with 0.920 / 0.855 / 0.682 / 0.733 no better than none on
  LongMemEval.

### What somebody else said counts less when the query names one speaker

- **Decision:** when exactly one author of what was found is named in the query, the turns of other authors get 0.6 of
  their score (`Tuning::other_speakers`) and a lower confidence. Nothing is dropped. Turns without an author and
  documents are left alone.
- **Alternatives:** leave it to the reader of the text, who sees the names; drop the turns of others; 0.5 to 0.8.
- **Reason:** in a conversation people mostly speak of themselves. LoCoMo has questions that ask one person about what
  the other one did. Their words lead to the wrong person's turn, and a model that reads it tends to answer. How sure
  the search is cannot tell them apart, because it finds just what the words say: every threshold loses as many answers
  as it avoids traps. The speaker can. In the questions that name one, 96% of the evidence is their own, but 21% in
  those misleading ones.
- **Measured** on LoCoMo, without and with it: with vectors 0.828 / 0.730 / 0.556 / 0.826 and 0.821 / 0.756 / 0.606 /
  0.844, by words 0.801 / 0.674 / 0.525 / 0.758 and 0.800 / 0.694 / 0.577 / 0.779. All gains but the first number are
  outside the 95% interval of chance. The misleading turn is among the first ten for 0.617 of those questions instead
  of 0.812 with vectors, and in 4000 characters for 0.803 instead of 0.916.
- **Limit:** LongMemEval has no names, so this rests on one benchmark, in which two people talk about their own lives.
  Where a group talks about somebody who is there as well, others know the answer more often. That is why the weight is
  mild and the confidence falls less than LoCoMo would justify: to a seventh of the odds, where it measures between an
  eighth and a fortieth.

### Confidence is a scale, and a gate only on request

- **Decision:** `Scores::confidence` is a logistic function of evidence and similarity, limited to 0.5. By default
  nothing is dropped because of it, and the gate of `Mode::Ask` stays at 0.15. `Query::min_confidence` makes it a gate,
  and `Context::confidence` is the highest one in a text.
- **Alternatives:** no such number; a gate on it; the score of a reranker.
- **Reason:** its factors were fitted on one benchmark and compared with the other. Up to one half it says about what is
  true, above that it promises 0.7 where 0.45 are true. It tells unrelated questions apart (AUC 0.92 and 0.96), but the
  unanswerable ones less well (0.76 on LongMemEval; 0.67 on LoCoMo, and 0.55 before it knew who speaks). A reranker does
  no better there (0.58 and 0.62). A gate that keeps out half of the unanswerable questions would lose a fifth to a half
  of the others.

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

### Vectors find on their own when somebody asked

- **Decision:** in `Mode::Ask` the nearest passages are candidates and pass the gate, however similar they are. In
  `Mode::Inject` a vector alone is enough only from a threshold: `Query::min_similarity`, then
  `Tuning::inject_similarity`, then the value the store has for its model (`set_min_similarity`). Without one, vectors
  only take part in the order there. A value above 1 for `min_similarity` brings that about in `Mode::Ask` as well.
- **Alternatives:** vectors only change the order of what words found, which was the default before; a fixed cosine; a
  threshold from the distribution of the similarities in the store, such as the mean and three standard deviations.
- **Reason:** a fifth of the evidence turns of LoCoMo shares no content word with its question
  ([242 of 1,192](comparison.md#where-memoryd-loses)). With vectors that only
  reorder, LoCoMo has 0.772 / 0.631 / 0.490 / 0.695 and LongMemEval 0.831 / 0.808 / 0.636 / 0.722; when they find on
  their own, with the fusion of that time and equal weights, 0.791 / 0.678 / 0.513 / 0.806 and 0.907 / 0.847 / 0.651 /
  0.750. Who asked can judge a poor hit but not a missing one.
- **Why no threshold from the distribution:** some passage always stands out. Whether a question is about the store or
  about another one can be told from the highest similarity with an AUC of 0.99 on LoCoMo and 0.88 on LongMemEval, but
  from its distance to the mean in standard deviations only with 0.59 and 0.86. A fixed cosine works for one model only:
  the value that keeps 95% of the unrelated questions out is 0.71 for one of the models tried and 0.87 for another. So
  it is recorded with the vectors.
- **Measured** in `Mode::Inject` with the threshold 0.72: some evidence comes back for 0.540 instead of 0.367 of the
  questions of LongMemEval and for 0.347 instead of 0.228 of those of LoCoMo. Unrelated questions stay silent in 0.962
  instead of 0.983 of the cases on LongMemEval, and in all on LoCoMo.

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

- **Decision:** the index has a column `author`, with the weight 1. What only the name of the author has does not count
  in the evidence of a turn, and a turn that has nothing else of the query is not a candidate. A word that is in the
  text counts, also when the name of the author has it or starts with it: `baker` finds what Ann Baker says about a
  baker, and `Müll` what Jörg Müller says about it.
- **Alternatives:** the author in the column `heading`; the role as well.
- **Reason:** "what did Tess say about retries" should prefer her turns, but her name alone must not return all of them.
  The role is `user` or `assistant` nearly everywhere and says nothing.

### Small stores count as part of a larger one

- **Decision:** for the order, and for the rule that a term in more than a quarter of the passages is common, a store
  counts as if it had at least 100 passages. For the evidence it is 1,000 (`Tuning::min_collection`).
- **Alternatives:** the real number of passages; 100 for everything, as before; 1,000 for everything.
- **Reason:** in a store with four passages, a word that occurs in two of them is not a common word. And in a store with
  150 memories about one person, their name is in all of them. "What hobbies does Lina have?" then found nothing,
  because the name weighed nothing against a word nobody had written. 1,000 for the order as well loses two of the 80
  questions of the main corpus, because words like "take" and "go" get too much weight next to the ones that matter.

### Edges have no separate "first seen"

- **Decision:** an edge has `valid_from` and `last_seen`.
- **Alternatives:** a third time for the first observation.
- **Reason:** `valid_from` is the time of the first observation for states and events alike, so the two would always be
  equal.

### Hints are a column of the index and never part of a result

- **Decision:** `put_hints` attaches text to a passage, a turn or a source. It is searched in a column of its own with a
  weight (`ColumnWeights::hints`, 1 by default), counts as evidence, and is returned by `hint` and an export only, and
  with `Options::embed_hints` by `pending_vectors`, for the model. The hints of a source count for each of its passages,
  like its title; those of a long turn stand with its first piece.
- **Length:** they do not count for the length of a passage. Otherwise good hints would make its own words count less.
- **They go with the text they are about.** A passage that is replaced loses them, because they may not hold any more.
  An empty hint says that there is nothing to add, so that `pending_hints` does not hand out the item again.
- **Vectors** are made without them unless a store is opened with `Options::embed_hints`. Then a passage whose hints
  change is pending again and keeps its old vector until there is a new one.
- **Cost:** writing a hint writes the index entry of the whole passage again, with what was there overwritten: 0.9 ms
  for each in a store of 5,000 passages, 1.8 ms with 100,000 and 2.9 ms with a million, a hundred in a call. Next to a
  model that thinks of them this is little; for a large store it is work for the background.
- **Alternatives:** a second index, which costs two queries for each word and needs its own rules for merging; hints in
  the text, which would show them; keywords in `metadata`, which is not searched.
- **Measured** on the 100 German questions in `tests/fixtures/multilingual`, by words, as first hit / among five /
  injected when nobody asked / injected for one of the 30 questions without an answer:

  | | first | among 5 | injected | for nothing |
  |---|---:|---:|---:|---:|
  | no hints | 0.771 | 0.843 | 0.257 | 0.000 |
  | written from the passages alone | 0.929 | 0.986 | 0.743 | 0.000 |
  | written with the questions in mind | 0.971 | 0.986 | 0.843 | 0.000 |

  The hints of the second row are up to eight keywords and two questions for each passage, by somebody who had not seen
  the questions. They were written once, no program makes them again, and other hints will do better or worse. The third
  row only shows that the mechanism works. All of it is a small invented corpus.

### Several stores are ranked apart and merged by their best passage

- **Decision:** `Federation` searches open stores one after the other and returns one list. With `Statistics::Separate`,
  the default, each store is ranked by its own numbers, exactly as if it were searched alone. Then each list as a whole
  is moved by how well its best passage matches: its BM25 score as a share of what the query asks for, which means the
  same in every store, and how far its nearest vector is above the average of all stores. A store that only has facts
  about what was asked has neither, and stays where the fusion puts it.
- **Privacy:** the order of a store's hits among each other, and their evidence, confidence and similarity, do not
  depend on the others, which a property test holds for words, vectors and facts. How many of them fit within limit,
  budget and `recent` does, and so does their fused score. With `Statistics::Shared` the frequencies of words are
  counted over all stores. The order of the hits of a public store then tells how common a word is in a private one.
- **What counts for the whole result:** limit, budget, `recent`, and the reranker. **What counts for each store:** the
  filter, the thresholds, the similarity each has for its model, `per_source`, because the same id can be two parts of
  one conversation, and the turns beside a hit. `context` puts different stores below different headings that name them.
- **Alternatives:** `ATTACH`, which would let one connection write to all files; every store's best passage as equally
  good, see the last row; the score of the fusion as it is, which is relative to the best passage of each store and so
  the same mistake.
- **Measured** on the development halves without vectors, every other session in a second store:

  | | LongMemEval | LoCoMo |
  |---|---|---|
  | one store | 0.831 / 0.832 / 0.700 / 0.809 | 0.800 / 0.694 / 0.577 / 0.780 |
  | separate | 0.819 / 0.839 / 0.705 / 0.807 | 0.801 / 0.703 / 0.576 / 0.785 |
  | shared | 0.831 / 0.832 / 0.700 / 0.809 | 0.800 / 0.694 / 0.577 / 0.780 |
  | every best passage equal, measured once with an earlier state and not recorded | 0.764 / 0.773 / 0.615 / 0.751 | 0.774 / 0.666 / 0.486 / 0.766 |

  With one session of ten in the second store, separate has 0.806 / 0.814 / 0.688 / 0.785 on LongMemEval, the largest
  loss that was measured. `memoryd-bench federation` repeats this, also with vectors.

### Typeahead has an index of its own, on request

- **Decision:** `Mode::Typeahead` needs an index that `set_typeahead` builds. It has words as they are written, and the
  `prefix` option of FTS5 for two, three and four letters. Triggers keep it up to date. A store without it has no table
  for it and gives an error for the mode.
- **The order** is a rule and no score: the title that is just what was typed, titles with more of the words in full,
  other titles, passages in the same way, and newer ones first among equals. A score of relevance would shuffle the list
  at every letter. The index has every title as one word too, so the exact one is found whatever else starts like it. Of
  each kind the two hundred matches stored last are ordered, so an old passage can be missing for a start that is
  everywhere.
- **A title stands for its source once,** with the last turn of a conversation. Its other turns are only hits when they
  have the words themselves, or a title that everybody types would fill the list with turns that say something else.
- **Single letters and digits:** in front of another word they have to be a word. Looking for everything that starts
  with one letter says nothing and took 26 ms in 100,000 passages (measured once, not recorded). At the end they decide
  the order and not what is found, because the list would otherwise vanish and come back between `plan b` and `plan
  board`. `C++` and `C#` have entries of their own.
- **`muell` and `Müll`:** folding makes `mull` of `Müll`, so who has no `ü` on the keyboard found nothing. In a store
  with German the query is looked up in both spellings, in every mode. The index stays as it is.
- **Several stores of which one has no index** are an error that names it. A result that leaves a store out would look
  complete, and a list of hits has no place to say so.
- **Alternatives:** the starts of stems in the main index, which has no entry for `happier` that starts with `happie`; a
  prefix index for the main table, which every store would pay for; no prefix index, with which two letters took 13 ms
  in 100,000 passages and 134 ms in a million (measured once, not recorded).
- **Cost:** the file gets up to a third larger and storing takes 1.5 to 3.5 times as long. With a million passages a
  word and the start of another take 2 ms at the median and 32 ms in one of a hundred cases. `benchmarks.md` has the
  times.

### A turn can have an id of the caller

- **Decision:** `Turn::key` is unique within a conversation. A turn that is stored again under its key is recognised by
  it. Another text replaces the old one under the same reference, and what was derived from the old text goes.
  `replace_turns` makes a conversation consist of exactly the given turns.
- **Order:** numbers say what came after what. So a stored turn behind a new one is stored again under a new number. A
  log that grows, shrinks or changes in place never comes to that.
- **Alternatives:** the id in `metadata`, which is no key and finds nothing; a position apart from the number, which
  every reader of a conversation would have to look up.

### Vectors are made in the background

- **Decision:** storing text never calls a model. `EmbeddingWorker` is a thread that notices writes, waits 200 ms for
  more of them, and embeds what is pending in steps of 16. Meanwhile the text is found by its words. It tries again
  after a failure and ends with the store.
- **No vector for text that is gone:** what changed while the model read it is not stored and stays pending.
- **Alternatives:** a model behind every write, see [above](#vectors-are-plain-data-and-a-model-is-an-argument); a queue
  in the file, which `passages_without_vector` already is.

### Mentions come from the vocabulary of the index

- **Decision:** the mentions of a word are read from an `fts5vocab` table, which exists for each connection and not in
  the file. The length of a passage is only looked up when the most it could score without any length reaches the best
  passages.
- **Alternatives:** `bm25()` with the length of every match, as in version 0.1, which cost about ten times as much for
  each match as listing it; keeping all lengths in memory.
- **Limits:** phrases of several words, and words outside of ASCII after folding, still go the old way, because FTS5
  splits some of them where this crate does not.
- **Results are the same,** apart from ties. Of 1,600 generated queries 13 return hits with equal scores in another
  order with 5,000 passages, and 1 with 100,000, where the old way had lost digits. The first hit is always the same.
  This was measured once and is not recorded. `benchmarks.md` has the times.

## Details

Smaller choices.

### Models of the command line tool

They are a crate of their own since version 0.2, `memoryd-models`, which the packages for Node.js and Python offer as an
optional package.

- **Off by default.** The feature `models` brings about 85 more crates and doubles the program from 11 to 21 MB. The
  default build stays without network code, and a test compares what is compiled in.
- **A model is loaded on first use and let go after five idle minutes,** or another time or never.
- **Its memory goes back to the system,** in the command line tool and the packages by themselves, and in a program with
  the crate if it uses the `ReleasingAllocator`. Freeing a model is not enough: the allocator of macOS keeps blocks of
  many megabytes for the next one that asks, and loading a model again asks for other sizes. It has no call that gives
  them back: `malloc_zone_pressure_relief` returned nothing. So blocks from 64 KiB on are memory mappings of their own,
  which end when they are freed. With glibc the crate also calls `malloc_trim`, whatever the allocator. Using a model
  takes the same time. The first call, which loads it, took between 7% less and 26% more, depending on model and system,
  in the single runs of `memory.jsonl`.

  Footprint of the process in MiB, loaded → after letting go for the first time, and the most after letting go in 50
  rounds of loading and letting go. Before, it has 1 to 2. `memory.jsonl` in the results of version 0.2 has more.

  | | `english` | `multilingual` | `compact` | `static` | `reranker` |
  |---|---:|---:|---:|---:|---:|
  | macOS, `ReleasingAllocator` | 71 → 13, 15 | 443 → 91, 91 | 252 → 48, 48 | 79 → 13, 14 | 48 → 11, 12 |
  | macOS, allocator of the system | 113 → 113, 146 | 596 → 92, 737 | 457 → 457, 1390 | 137 → 137, 666 | 81 → 81, 109 |
  | Linux with glibc, `ReleasingAllocator` | 71 → 9, 10 | 425 → 9, 10 | 481 → 9, 9 | 96 → 7, 8 | 49 → 8, 9 |
  | Linux with glibc, allocator of the system | 82 → 29, 45 | 434 → 33, 61 | 364 → 30, 71 | 101 → 7, 8 | 62 → 27, 33 |
  | Linux with musl, either | 65 → 5, 6 | 421 → 8, 11 | 223 → 10, 11 | 78 → 5, 5 | 44 → 5, 6 |

  The MCP server of the command line tool had 4 MiB before the first question, 250 with `compact` and 46 after five idle
  minutes, the second time 251 and 42. In Node.js and Python the packages come back to within 10 to 50 MiB of where they
  were, and with `multilingual` to 90 the first time. These were measured once on macOS and are not recorded. Windows
  was not measured. Its allocator gives blocks from about 1 MiB on back by itself, and a test of the crate checks that
  it does.
- **Alternatives for the memory:** a process of its own for the model, which ends when it is idle and leaves nothing. It
  would save the last 10 to 50 MiB and needs a program to start, which a library does not have, a protocol, and a copy
  of every text. Mapping the file of the model: `rten` copies the weights of an ONNX file anyway and packs them once
  more, and the tokenizer of `multilingual` alone takes 335 MiB (measured once). The allocator mimalloc: 7 to 28 MiB
  after a forced collection and 486 without one, as another library in C.
- **Threads** are bounded. An application gets half of the processors and at most four by default, the command line tool
  up to 16.
- **One command downloads.** `models download` gets `compact` unless another one is named, from pinned revisions with
  checksums. From then on the command line tool uses it unasked, but never a model for English alone. A search or
  an import never starts a download, and a missing model is an error or a warning that names the command.
- **The runtime is `rten`,** which is written in Rust, reads the published ONNX files and builds wherever the rest does.
  Passages per second and thread for `bge-small-en-v1.5`, measured on a busy machine and only good for comparing: `rten`
  8 and with eight-bit weights 9 to 16, ONNX Runtime 11, `candle` 4 and with Apple's Accelerate 22. `candle` on the GPU
  of a Mac reaches 241 in all, `rten` with eight-bit weights on 16 threads about 500. ONNX Runtime is a C++ library that
  its Rust wrapper downloads while it is built, has no prebuilt version for musl, and the wrapper changes its interface
  between release candidates. `rten` is at 0.24, the last version that builds with Rust 1.89.
- **Eight-bit weights** are a quarter of the size and find the same: LoCoMo 0.804 / 0.688 / 0.540 / 0.792 instead of
  0.801 / 0.687 / 0.541 / 0.801, LongMemEval 0.916 / 0.861 / 0.702 / 0.781 instead of 0.911 / 0.855 / 0.694 / 0.786. The
  files use only half of the range, which older x86 processors need for exact sums.
- **The English model** is `bge-small-en-v1.5`. Share of the evidence among the first ten, merged with words, on
  LongMemEval and LoCoMo, with the size of the unquantised weights:

  | model | LongMemEval | LoCoMo | MB | licence |
  |---|---:|---:|---:|---|
  | bge-small-en-v1.5 | 0.857 | 0.694 | 133 | MIT |
  | bekko-embedding-v1-a25m, multilingual | 0.841 | 0.717 | 493 | MIT |
  | nomic-embed-text-v1.5 | 0.833 | 0.727 | 547 | Apache-2.0 |
  | snowflake-arctic-embed-s | 0.808 | 0.727 | 133 | Apache-2.0 |
  | multilingual-e5-small, multilingual | 0.845 | 0.689 | 471 | MIT |
  | bekko-embedding-v1-a8m, multilingual | 0.830 | 0.701 | 212 | MIT |
  | snowflake-arctic-embed-xs | 0.805 | 0.686 | 90 | Apache-2.0 |
  | gte-small | 0.783 | 0.704 | 67 | MIT |
  | all-MiniLM-L6-v2 | 0.800 | 0.669 | 91 | Apache-2.0 |
  | granite-embedding-30m-english | 0.775 | 0.656 | 61 | Apache-2.0 |

  The first five are too close to call. `bge-small-en-v1.5` is small, widely used, and a plain BERT that one small
  runtime can run together with the other two.
- **Two smaller multilingual models** came with version 0.2. Measured on an Apple M5 Ultra with four threads, the memory
  of the process with the model loaded, and the merged search on the development halves and on the German questions of
  `tests/fixtures/multilingual`:

  | | `multilingual` | `compact` | `static` |
  |---|---:|---:|---:|
  | model | multilingual-e5-small | bekko-embedding-v1-a8m | bekko-static-embedding-v1, 256 dimensions |
  | download, MB | 135 | 164 | 57 |
  | memory, MiB | 443 | 252 | 79 |
  | short passages per second | 406 | 480 | 29,767 |
  | a question, ms | 1.84 | 0.84 | 0.06 |
  | LongMemEval: sessions / share@10 / nDCG@10 / in 4000 | 0.903 / 0.855 / 0.726 / 0.838 | 0.895 / 0.860 / 0.717 / 0.840 | 0.882 / 0.861 / 0.713 / 0.842 |
  | LoCoMo, the same | 0.823 / 0.750 / 0.608 / 0.831 | 0.817 / 0.756 / 0.613 / 0.838 | 0.772 / 0.676 / 0.538 / 0.780 |
  | German: first / among 5 | 0.857 / 0.971 | 0.857 / 0.957 | 0.814 / 0.971 |

  Without vectors LongMemEval has 0.831 / 0.832 / 0.700 / 0.809, LoCoMo 0.800 / 0.694 / 0.577 / 0.780, and the German
  questions 0.771 / 0.843. So `compact` finds nearly as much as `multilingual` and is the one to choose for a new store
  in several languages. It needs a little more than half of the memory with musl and on macOS with the
  `ReleasingAllocator`, and three quarters on macOS without it. With glibc it needs 364 instead of 434 MiB with the
  allocator of the system, and more with the `ReleasingAllocator`, 481 instead of 425. `static` is for an application
  that must stay small: it helps with documents and long texts, and harms the order of short turns of people who know
  each other. For English alone `english` needs 71 MiB and is the best of them on LongMemEval. The file of `compact` is
  the one its authors recommend: its table of words, three quarters of the file, has eight-bit numbers, and its network
  has full ones. Their versions with eight bits everywhere do not run in `rten`, and 512 dimensions of `static` found no
  more than 256 on the notes; both were tried once and not recorded.
- **The thresholds for injection** of the last three are 0.875, 0.52 and 0.53. They keep 0.925 to 0.940 of the unrelated
  questions silent on LongMemEval, 0.986 to 0.993 on LoCoMo, and all but at most one of the 50 unanswerable questions of
  the notes. For `multilingual` 0.85 is better in a store of short notes: it answers 0.686 of the German questions
  unasked instead of 0.400 and none of the unanswerable ones. On the long English texts of LongMemEval it speaks up for
  a quarter of the unrelated questions (measured once, not recorded).
- **The multilingual model** is `multilingual-e5-small`, for the same reason. On the German and Spanish notes in
  `tests/fixtures/languages`, 16 questions share no word with their answer. The search by words finds none of these
  answers among the first three, with the English model it is 7, with the multilingual one all 16. The 12 questions that
  repeat words are answered in first place by all three. These are 24 notes, written for this test.
- **No client for an embeddings service.** It would be a second way to do what `put_vectors` allows in a few lines, with
  keys, retries and rate limits, and it would send the content of a memory to a server. Who wants that writes it with
  the library or a binding, where it is visible.

### References

- **Numbers are never reused.** `#<n>` is a number given once, not a position. Replacing a document keeps the numbers of
  unchanged passages. A new source starts above the highest number of any deleted source, so a deleted id that comes
  back cannot revive an old reference, and the store does not have to remember which ids were deleted. In a store
  without deletions the first passage of a document is `#0`, after one it can be any number.
- **Entities are different.** Their ids come from the caller. A merged id leads to the entity that was kept, and a
  deleted one can be given again. Making them unique would take the choice of the id away from the caller.
- **Ids are unique across documents and conversations**, because `delete_source` and `source` take only an id.
- **A single turn can be deleted**, and its number is not given again. A conversation without turns stays, because it
  can go on. A passage cannot be deleted, because a document is what was stored as a whole.
- **An observation has no id** and is deleted by its content, which already makes it unique. It needs its time, so that
  no call can delete more than one.
- **What was deleted is not recorded.** A list of deleted ids with their times would allow an audit, but ids are chosen
  by the caller and often say what a text was about, as in `notes/therapy`. After a deletion nothing should. The numbers
  of deleted sources are remembered only as the highest one. A layer that needs a history of changes keeps one of its
  own, outside of the store or as a document in it.

### Collections and metadata

- **Prefixes stop at a `/`.** `mira` stands for `mira` and `mira/planner` and not for `mirabel`. With plain prefixes the
  scope of one user would contain those of others whose name begins alike. It is a range in the index over the label.
- **Metadata is compared in a scan** of the sources that pass the other filters, by equality of top-level keys. An index
  would need one row for every key of every source, for keys nobody may ever ask for. With a collection the scan is as
  short as the collection.
- **A turn has metadata of its own.** A filter looks there first and then at the conversation, key by key.
- **The field is called `metadata`** and not `meta`, as everywhere else. Exports have format version 2 with that name;
  version 1 is still read.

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

### Content in several languages

- **Decision:** words are not translated. A question crosses languages with a multilingual model, or because it is asked
  in several: `Query::phrasings` takes the same question up to seven more times. Each phrasing is searched on its own
  and has to pass the gate on its own. A hit gets the best evidence, similarity and confidence of any, and nothing adds
  up, so many weak matches make no good one. The time grows with the number of phrasings.
- **Measured** on the 24 notes and 56 questions in `tests/fixtures/multilingual/mixed`, `mixed.txt` in the results. The
  share with the answer among the first five for questions in the language of the note with other words (7) and in
  another language without a word in common (14), the latter injected, the share of the 12 questions without an answer
  for which something comes back when asked, and the time of a search with the vectors of the question, in milliseconds:

  | | other words | other language | injected | for nothing | ms |
  |---|---:|---:|---:|---:|---:|
  | words | 0.286 | 0.000 | 0.000 | 0.333 | 0.2 |
  | words, four phrasings | 1.000 | 1.000 | 0.929 | 0.417 | 0.6 |
  | `compact` | 1.000 | 1.000 | 0.143 | 1.000 | 1.1 |
  | `compact`, four phrasings | 1.000 | 1.000 | 0.929 | 1.000 | 4.1 |
  | `multilingual` | 1.000 | 0.857 | 0.000 | 1.000 | 2.1 |
  | `multilingual`, four phrasings | 1.000 | 1.000 | 1.000 | 1.000 | 8.2 |
  | `static` | 0.857 | 0.929 | 0.000 | 1.000 | 0.3 |
  | `static`, four phrasings | 1.000 | 1.000 | 0.929 | 1.000 | 1.0 |

No way injects anything for a question without an answer. The 23 questions with the words, a compound, an identifier or
a name of their note are all answered by words. The four phrasings are the question, its translations and one other
wording, written by hand by somebody who knew the notes: they show what is possible, not how often it works.
- **Alternatives:** the sum of the matches of all phrasings, which would let weak ones add up; one query with the words
  of all of them, in which every phrasing makes the others look less complete.
- **Limit:** context that nobody asked for has no model before it that translates, and vectors alone hardly pass the
  strict gate. Hints in the other languages do.

### Languages

- **Languages without a stemmer** find a word of more than four letters also by its start without the last two. Of 40
  words with another ending than in ten Polish, Czech, Turkish and Finnish sentences each, that found 10, 9, 9 and 3 of
  ten. An index of all pieces of three letters, which FTS5 offers, found 2, 0, 4 and 2 as whole words and takes 2.8
  times the size of the text, where the index of words takes 0.5. Asked for 60% of the pieces it found 8, 9, 10 and 4,
  with more wrong hits, for the same size. So there is none. Measured once, not recorded.

- **Every passage has its language**, told by stop words, which count 2, or 1 with a capital, by letters that only some
  languages have, and by endings. A language needs 2 points and 2 more than any other one, and a sentence in another
  language than its passage needs 6. What is not clear follows the text before it in the same source, and else it is
  English if nothing speaks against that, or not stemmed. The result is noted in the file. A wrong guess hides nothing:
  the query looks for each word in all languages of the store, so a word always finds itself. Of 117,485 messages of
  the English benchmarks about 390 were taken for something else, nearly all of them rightly (looked through once, not
  recorded).
- **Words in the index carry their language**, except English ones. So `casa` and `case` have nothing in common, and a
  store in English is as large as before, but for one page of 4 KiB.
- **The setting belongs to the store**, because all processes must analyse text the same way. `Options::languages` is
  used when the file is created, `set_languages` changes it later and builds the index again. A list is a restriction. A
  store that had English alone, the default until version 0.2.1, is set to `auto`. The command line tool stops when
  `--languages` names others than those of an existing store, and with the variable `MEMORYD_LANGUAGES`, which is set
  once for many stores, it goes on with a note. It never builds an index again unasked, because that takes seconds and
  changes what is found.
- **Ten languages** have a list of stop words: Danish, Dutch, English, French, German, Italian, Norwegian, Portuguese,
  Spanish, Swedish. Since version 0.2 the lists other than the English one have all articles, pronouns, prepositions,
  conjunctions, auxiliary and modal verbs and question words. A word such as `viel` or `soll` that no note has made half
  of a question unanswerable before. The English list stays as the benchmarks were run with it.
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
- Prefixes of keys count inside a word too, as in `OPENAI_sk-…`. Where that could hit ordinary words, the
  match needs a digit.
- A private key block needs key material. The bare line `-----BEGIN … KEY-----` in a sentence stays, and so does the
  text after it.
- A hook that returns an error rejects the write. What it may do itself is under
  [A hook can call the store that has called it](#a-hook-can-call-the-store-that-has-called-it).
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

### A cap per source

- **Decision:** `Query::DEFAULT_PER_SOURCE` is 8 passages.
- **Alternatives:** 2, which keeps more sources apart; 6, 10 and 12; no cap.
- **Reason:** the evidence for a question is often in several turns of one conversation, and a cap of 2 loses a tenth of
  it. Without a cap one long document could fill the whole result. Between 6 and 12 the benchmarks show no consistent
  difference. They have no documents and would not show what a long one does.

### Values the fixtures cannot confirm

- `per_source` comes from two conversational benchmarks only. On the fixtures, which have documents, 2 and 8 gave the
  same numbers. It is the first to check again when a benchmark with many documents is added.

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
- **Reason:** the constant says which terms are no evidence, and it is the floor of the evidence. With 1 a word in most
  passages would count as full evidence. Common terms can still help with the order, see
  [above](#common-words-order-but-are-no-evidence).
