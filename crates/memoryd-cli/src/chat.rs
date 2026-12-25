use std::collections::HashMap;
use std::path::PathBuf;

use clap::Args;
use memoryd::{Conversation, Timestamp, Turn};
use serde::Deserialize;
use serde_json::Value;

use crate::failure::Failure;
use crate::input::Input;
use crate::languages::NewStore;
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// Store conversation turns from JSON Lines
///
/// Each line is one turn: {"conversation", "role", "text"} and optionally "author", "time" (RFC 3339), "title",
/// "collection" and "conversation_metadata" of the conversation, and "metadata" and "key" of the turn. Turns with a time
/// that are already stored are skipped, so a growing log can be imported again. A turn with a key, which is an id of your
/// own, replaces the one with the same key. Nothing is stored when a line is malformed.
#[derive(Args)]
pub struct ImportChat {
    /// The file, or - for stdin
    file: PathBuf,
    /// Make every conversation in the file consist of exactly the turns given here, for a log that was edited or shortened
    #[arg(long)]
    replace: bool,
    #[command(flatten)]
    new: NewStore,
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
    key: Option<String>,
    conversation_metadata: Option<Value>,
}

impl ImportChat {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        let conversations = group(Input::open(&self.file)?.json_lines()?);
        location.create_with(&self.new, |store| {
            for (conversation, turns) in conversations {
                let stored = if self.replace {
                    store.replace_turns(conversation, &turns)?
                } else {
                    store.put_turns(conversation, &turns)?
                };
                output.step(&stored, |stored| render::stored(stored, "turn"))?;
            }
            Ok(())
        })
    }
}

/// The turns of each conversation, in the order the conversations first appear. The last title, collection and
/// metadata of each count.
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
        if let Some(metadata) = line.conversation_metadata {
            conversation.metadata = Some(metadata);
        }
        turns.push(Turn {
            author: line.author,
            time: line.time,
            metadata: line.metadata,
            key: line.key,
            ..Turn::new(line.role, line.text)
        });
    }
    conversations
}
