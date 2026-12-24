//! LongMemEval, the cleaned `S` variant: one history of about 50 sessions per question.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use jiff::civil::DateTime;
use memoryd::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::data::{BenchTurn, Dataset, Instance, Question, Session, TurnId, UNANSWERABLE};

#[derive(Deserialize)]
struct Entry {
    question_id: String,
    question_type: String,
    question: String,
    /// A text or a number.
    answer: Value,
    question_date: String,
    haystack_dates: Vec<String>,
    haystack_session_ids: Vec<String>,
    haystack_sessions: Vec<Vec<Message>>,
    answer_session_ids: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
    #[serde(default)]
    has_answer: Option<bool>,
}

pub fn load(path: &Path) -> Result<Dataset> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text)
}

fn parse(text: &str) -> Result<Dataset> {
    let entries: Vec<Entry> = serde_json::from_str(text).context("LongMemEval format")?;
    Ok(Dataset {
        name: "longmemeval",
        instances: entries.into_iter().map(instance).collect::<Result<_>>()?,
        unresolved_evidence: 0,
    })
}

fn instance(entry: Entry) -> Result<Instance> {
    let id = &entry.question_id;
    ensure!(
        entry.haystack_sessions.len() == entry.haystack_dates.len()
            && entry.haystack_sessions.len() == entry.haystack_session_ids.len(),
        "{id}: sessions, dates and ids differ in number"
    );
    let answerable = !id.ends_with("_abs");
    let mut sessions = Vec::new();
    for ((name, date), messages) in entry
        .haystack_session_ids
        .into_iter()
        .zip(&entry.haystack_dates)
        .zip(entry.haystack_sessions)
    {
        sessions.push((timestamp(date)?, name, messages));
    }
    // An application stores sessions as they happen; the file is not always in that order. The sort is stable.
    sessions.sort_by_key(|(time, _, _)| *time);

    let mut gold_turns = Vec::new();
    let mut gold_sessions = Vec::new();
    if answerable {
        for (session, (_, name, messages)) in sessions.iter().enumerate() {
            if entry.answer_session_ids.contains(name) {
                gold_sessions.push(session);
            }
            for (turn, message) in messages.iter().enumerate() {
                if message.has_answer == Some(true) {
                    gold_turns.push(TurnId { session, turn });
                }
            }
        }
        ensure!(
            !gold_turns.is_empty(),
            "{id}: no turn is marked as evidence"
        );
    }
    let question = Question {
        kind: if answerable {
            entry.question_type
        } else {
            UNANSWERABLE.to_owned()
        },
        time: timestamp(&entry.question_date)?,
        id: entry.question_id,
        text: entry.question,
        answer: crate::data::plain(&entry.answer),
        answerable,
        gold_turns,
        gold_sessions,
    };
    let sessions = sessions
        .into_iter()
        .map(|(time, _, messages)| Session {
            time,
            turns: messages
                .into_iter()
                .map(|message| BenchTurn {
                    role: message.role,
                    author: None,
                    text: message.content,
                })
                .collect(),
        })
        .collect();
    Ok(Instance {
        id: question.id.clone(),
        sessions,
        questions: vec![question],
        named_speakers: false,
    })
}

/// `2024/03/20 (Wed) 10:00`, taken as UTC because the dataset names no zone.
fn timestamp(text: &str) -> Result<Timestamp> {
    let time = DateTime::strptime("%Y/%m/%d (%a) %H:%M", text)
        .with_context(|| format!("date {text:?}"))?;
    Ok(format!("{time}Z").parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../tests/samples/longmemeval.json");

    #[test]
    fn sessions_are_in_order_and_evidence_follows_them() {
        let dataset = parse(SAMPLE).unwrap();
        let instance = &dataset.instances[0];
        let question = &instance.questions[0];
        assert_eq!(instance.sessions[0].time.to_string()[..10], *"2024-02-28");
        assert_eq!(question.kind, "single-session-user");
        assert_eq!(question.gold_sessions, [1]);
        assert_eq!(
            question.gold_turns,
            [TurnId {
                session: 1,
                turn: 0
            }]
        );
        assert!(instance.sessions[1].turns[0].text.contains("cello"));
    }

    #[test]
    fn abstention_questions_have_no_gold() {
        let question = &parse(SAMPLE).unwrap().instances[1].questions[0];
        assert!(!question.answerable);
        assert_eq!(question.kind, UNANSWERABLE);
        assert!(question.gold_turns.is_empty() && question.gold_sessions.is_empty());
    }
}
