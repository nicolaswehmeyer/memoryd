use std::collections::HashMap;
use std::path::PathBuf;

use clap::Args;
use memoryd::{Conversation, Timestamp, Turn};
use serde::Deserialize;
use serde_json::Value;

use crate::failure::Failure;
use crate::input::Input;
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// Store conversation turns from JSON Lines
///
/// Each line is one turn: {"conversation", "role", "text"} and optionally "author", "time" (RFC 3339), "title" and
/// "collection" of the conversation and "metadata" of the turn. Turns with a time that are already stored are skipped, so a growing log can be imported again. Nothing
/// is stored when a line is malformed.
#[derive(Args)]
pub struct ImportChat {
    /// The file, or - for stdin
    file: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    conversation: String,
    role: String,
    text: String,
    author: Option<String>,
    time: Option<Timestamp>,
    title: Option<String>,
    collection: Option<String>,
    #[serde(default)]
    metadata: Value,
}

impl ImportChat {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        let conversations = group(Input::open(&self.file)?.json_lines()?);
        location.create_with(|store| {
            for (conversation, turns) in conversations {
                let stored = store.put_turns(conversation, &turns)?;
                output.step(&stored, |stored| render::stored(stored, "turn"))?;
            }
            Ok(())
        })
    }
}

/// The turns of each conversation, in the order the conversations first appear. The last title and collection count.
fn group(lines: Vec<Line>) -> Vec<(Conversation, Vec<Turn>)> {
    let mut conversations: Vec<(Conversation, Vec<Turn>)> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for line in lines {
        let position = *positions
            .entry(line.conversation.clone())
            .or_insert_with(|| {
                conversations.push((line.conversation.into(), Vec::new()));
                conversations.len() - 1
            });
        let (conversation, turns) = &mut conversations[position];
        conversation.title = line.title.or(conversation.title.take());
        conversation.collection = line.collection.or(conversation.collection.take());
        turns.push(Turn {
            author: line.author,
            time: line.time,
            metadata: line.metadata,
            ..Turn::new(line.role, line.text)
        });
    }
    conversations
}
