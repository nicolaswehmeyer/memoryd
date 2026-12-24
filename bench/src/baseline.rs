//! The baseline: search the log. Raw turns in an FTS5 table with the default tokenizer and the default `bm25()`.

use anyhow::Result;
use rusqlite::{Connection, params};

use crate::data::{Instance, TurnId};
use crate::metrics::Ranked;

pub struct Baseline {
    connection: Connection,
}

impl Baseline {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; \
             CREATE VIRTUAL TABLE log USING fts5(text, session UNINDEXED, turn UNINDEXED);",
        )?;
        Ok(Self { connection })
    }

    /// One transaction per session, like the library.
    pub fn add_instance(&mut self, instance: &Instance) -> Result<()> {
        for (session, content) in instance.sessions.iter().enumerate() {
            let turns = content.turns.iter().enumerate();
            self.add(
                turns.map(|(turn, content)| (TurnId { session, turn }, content.text.as_str())),
            )?;
        }
        Ok(())
    }

    pub fn add<'a>(&mut self, turns: impl Iterator<Item = (TurnId, &'a str)>) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction
                .prepare_cached("INSERT INTO log (text, session, turn) VALUES (?1, ?2, ?3)")?;
            for (id, text) in turns {
                insert.execute(params![text, id.session as i64, id.turn as i64])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// The best turns with any word of the query. With a budget the last text is cut, as the library does it.
    pub fn search(&self, text: &str, limit: usize, budget: Option<usize>) -> Result<Vec<Ranked>> {
        let query = match_any(text);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.connection.prepare_cached(
            "SELECT session, turn, text FROM log WHERE log MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let mut rows = statement.query(params![query, limit as i64])?;
        let mut remaining = budget.unwrap_or(usize::MAX);
        let mut found = Vec::new();
        while remaining > 0
            && let Some(row) = rows.next()?
        {
            let length = row.get_ref(2)?.as_str()?.chars().count();
            let turn = TurnId {
                session: row.get::<_, i64>(0)? as usize,
                turn: row.get::<_, i64>(1)? as usize,
            };
            let chars = length.min(remaining);
            remaining -= chars;
            found.push(Ranked {
                turn: Some(turn),
                chars,
            });
        }
        Ok(found)
    }
}

/// The words of a question joined by OR; with the implicit AND of FTS5 hardly any question would find a turn.
fn match_any(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_quoted_and_joined() {
        assert_eq!(match_any("Who's \"Ada\"?"), r#""Who" OR "s" OR "Ada""#);
        assert_eq!(match_any("?!"), "");
    }

    #[test]
    fn the_budget_cuts_the_last_turn() {
        let directory = tempfile::tempdir().unwrap();
        let mut baseline = Baseline::open(&directory.path().join("log.db")).unwrap();
        let id = |turn| TurnId { session: 0, turn };
        let turns = [
            (id(0), "red kettle"),
            (id(1), "blue door"),
            (id(2), "a red red door"),
        ];
        baseline.add(turns.into_iter()).unwrap();
        let chars = |budget| -> Vec<usize> {
            let found = baseline.search("red", 10, budget).unwrap();
            found.iter().map(|result| result.chars).collect()
        };
        assert_eq!(chars(None).iter().sum::<usize>(), 24);
        assert_eq!(chars(Some(16)).iter().sum::<usize>(), 16);
    }
}
