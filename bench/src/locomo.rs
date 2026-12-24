//! LoCoMo: ten long conversations between two people, each with many questions.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use anyhow::{Context, Result, bail};
use jiff::civil::DateTime;
use memoryd::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::data::{BenchTurn, Dataset, Instance, Question, Session, TurnId};

/// Questions about something that was said, but not by or about the person the question names.
pub const ADVERSARIAL: &str = "adversarial";

#[derive(Deserialize)]
struct Sample {
    sample_id: String,
    /// `session_<n>`, `session_<n>_date_time` and the names of the speakers.
    conversation: BTreeMap<String, Value>,
    qa: Vec<Qa>,
}

#[derive(Deserialize)]
struct Qa {
    question: String,
    category: u8,
    /// A text or a number; adversarial questions have none.
    #[serde(default)]
    answer: Value,
    #[serde(default)]
    evidence: Vec<String>,
}

#[derive(Deserialize)]
struct Dialog {
    speaker: String,
    dia_id: String,
    text: String,
    #[serde(default)]
    blip_caption: Option<String>,
}

pub fn load(path: &Path) -> Result<Dataset> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text)
}

fn parse(text: &str) -> Result<Dataset> {
    let samples: Vec<Sample> = serde_json::from_str(text).context("LoCoMo format")?;
    let mut unresolved_evidence = 0;
    let instances = samples
        .into_iter()
        .map(|sample| instance(sample, &mut unresolved_evidence))
        .collect::<Result<_>>()?;
    Ok(Dataset {
        name: "locomo",
        instances,
        unresolved_evidence,
    })
}

fn instance(mut sample: Sample, unresolved: &mut usize) -> Result<Instance> {
    let mut dated = Vec::new();
    for (key, value) in &mut sample.conversation {
        let number = key.strip_prefix("session_").map(str::parse::<usize>);
        if let Some(Ok(number)) = number {
            let dialogs: Vec<Dialog> = serde_json::from_value(value.take())
                .with_context(|| format!("{} {key}", sample.sample_id))?;
            dated.push((number, dialogs));
        }
    }
    dated.sort_by_key(|(number, _)| *number);

    let mut sessions = Vec::new();
    let mut turns = HashMap::new();
    for (number, dialogs) in dated {
        let key = format!("session_{number}_date_time");
        let date = sample
            .conversation
            .get(&key)
            .and_then(Value::as_str)
            .with_context(|| format!("{} has no {key}", sample.sample_id))?;
        let time = timestamp(date)?;
        let session = sessions.len();
        for (turn, dialog) in dialogs.iter().enumerate() {
            turns.insert(dialog.dia_id.clone(), TurnId { session, turn });
        }
        sessions.push(Session {
            time,
            turns: dialogs.into_iter().map(turn).collect(),
        });
    }
    let Some(last) = sessions.last().map(|session| session.time) else {
        bail!("{} has no sessions", sample.sample_id);
    };

    let mut questions = Vec::new();
    for (index, qa) in sample.qa.into_iter().enumerate() {
        let mut gold = BTreeSet::new();
        // A few labels hold several ids in one string.
        for id in qa
            .evidence
            .iter()
            .flat_map(|label| label.split([' ', ';', ',']))
            .filter(|id| !id.is_empty())
        {
            match turns.get(id) {
                Some(turn) => {
                    gold.insert(*turn);
                }
                None => *unresolved += 1,
            }
        }
        let sessions: BTreeSet<usize> = gold.iter().map(|turn| turn.session).collect();
        questions.push(Question {
            id: format!("{}/{index}", sample.sample_id),
            kind: category(qa.category)?.to_owned(),
            text: qa.question,
            answer: crate::data::plain(&qa.answer),
            time: last,
            answerable: qa.category != 5,
            gold_turns: gold.into_iter().collect(),
            gold_sessions: sessions.into_iter().collect(),
        });
    }
    Ok(Instance {
        id: sample.sample_id,
        sessions,
        questions,
        named_speakers: true,
    })
}

/// The text of a turn. A shared picture is part of it by its caption, as in the retrieval code of the benchmark.
fn turn(dialog: Dialog) -> BenchTurn {
    let text = match dialog.blip_caption {
        Some(caption) if !caption.is_empty() => format!("{}\n[shares {caption}]", dialog.text),
        _ => dialog.text,
    };
    BenchTurn {
        role: "user".to_owned(),
        author: Some(dialog.speaker),
        text,
    }
}

/// The numbers are those of the evaluation code of the benchmark, the names those of the paper.
fn category(number: u8) -> Result<&'static str> {
    Ok(match number {
        1 => "multi-hop",
        2 => "temporal",
        3 => "open-domain",
        4 => "single-hop",
        5 => ADVERSARIAL,
        _ => bail!("unknown category {number}"),
    })
}

/// `4:10 pm on 21 April, 2024`, taken as UTC because the dataset names no zone.
fn timestamp(text: &str) -> Result<Timestamp> {
    let time = DateTime::strptime("%I:%M %p on %d %B, %Y", text)
        .with_context(|| format!("date {text:?}"))?;
    Ok(format!("{time}Z").parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../tests/samples/locomo.json");

    #[test]
    fn evidence_is_resolved_to_turns() {
        let dataset = parse(SAMPLE).unwrap();
        let instance = &dataset.instances[0];
        assert_eq!(instance.sessions.len(), 2);
        assert_eq!(
            instance.sessions[1].time.to_string()[..16],
            *"2024-05-02T00:05"
        );
        let question = &instance.questions[0];
        assert_eq!(question.id, "sample-1/0");
        assert_eq!(question.kind, "multi-hop");
        assert_eq!(
            question.gold_turns,
            [
                TurnId {
                    session: 0,
                    turn: 0
                },
                TurnId {
                    session: 1,
                    turn: 1
                }
            ]
        );
        assert_eq!(question.gold_sessions, [0, 1]);
        assert_eq!(dataset.unresolved_evidence, 1);
    }

    #[test]
    fn adversarial_questions_are_unanswerable() {
        let question = &parse(SAMPLE).unwrap().instances[0].questions[1];
        assert!(!question.answerable);
        assert_eq!(question.gold_sessions, [1]);
    }

    #[test]
    fn a_picture_is_part_of_the_turn() {
        let turn = &parse(SAMPLE).unwrap().instances[0].sessions[1].turns[1];
        assert_eq!(turn.author.as_deref(), Some("Ines"));
        assert_eq!(turn.text, "It even holds apples!\n[shares a willow basket]");
    }
}
