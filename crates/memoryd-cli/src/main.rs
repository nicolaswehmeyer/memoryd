//! The `memoryd` command: the library on the command line and as an MCP server.

#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod add;
mod chat;
mod entity;
mod failure;
mod hints;
mod input;
mod languages;
mod mcp;
#[cfg(feature = "models")]
mod models;
#[cfg(not(feature = "models"))]
#[path = "words.rs"]
mod models;
mod observe;
mod output;
mod relation;
mod render;
mod search;
mod store;
mod transfer;

use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

use failure::Failure;
use output::Output;
use store::Location;

/// A model that was let go leaves the process this way.
#[cfg(feature = "models")]
#[global_allocator]
static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;

/// Long-term memory for AI agents in one local file.
#[derive(Parser)]
#[command(name = "memoryd", version, disable_help_subcommand = true)]
struct Cli {
    #[command(flatten)]
    location: Location,
    #[command(flatten)]
    output: Output,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Add(add::Add),
    ImportChat(chat::ImportChat),
    Search(search::Search),
    Open(search::Open),
    Show(search::Show),
    Observe(observe::Observe),
    /// Declare and list what relations mean
    #[command(subcommand)]
    Relation(relation::Relation),
    /// Store, read, merge and delete entities
    #[command(subcommand)]
    Entity(entity::Entity),
    /// Attach words to items that a search finds them by and never shows
    #[command(subcommand)]
    Hints(hints::Hints),
    /// Show, change and list the languages whose words a search recognises in all their forms
    #[command(subcommand)]
    Languages(languages::Command),
    Typeahead(store::Typeahead),
    Link(search::Link),
    Export(transfer::Export),
    Import(transfer::Import),
    Backup(transfer::Backup),
    Delete(store::Delete),
    /// Make sure that text deleted before is in none of the store's files
    Purge,
    Sources(store::Sources),
    #[cfg(feature = "models")]
    Embed(models::Embed),
    /// Download and list the models for `embed` and `search --rerank`
    #[cfg(feature = "models")]
    #[command(subcommand)]
    Models(models::Command),
    /// Show counts and sizes
    Stats,
    Mcp(mcp::Mcp),
}

fn main() -> ExitCode {
    let result = match Cli::try_parse() {
        Ok(cli) => run(cli),
        // Help, asked for or because the command is missing, and the version.
        Err(error)
            if !error.use_stderr()
                || error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand =>
        {
            error.exit()
        }
        Err(error) => Err(Failure::arguments(&error)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.report(),
    }
}

fn run(cli: Cli) -> Result<(), Failure> {
    let Cli {
        location,
        output,
        command,
    } = cli;
    match command {
        Command::Add(add) => add.run(&location, output),
        Command::ImportChat(import) => import.run(&location, output),
        Command::Search(search) => search.run(&location, output),
        Command::Open(open) => open.run(&location, output),
        Command::Show(show) => show.run(&location, output),
        Command::Observe(observe) => observe.run(&location, output),
        Command::Relation(relation) => relation.run(&location, output),
        Command::Entity(entity) => entity.run(&location, output),
        Command::Hints(hints) => hints.run(&location, output),
        Command::Languages(languages) => languages.run(&location, output),
        Command::Typeahead(typeahead) => typeahead.run(&location, output),
        Command::Link(link) => link.run(&location, output),
        Command::Export(export) => export.run(&location, output),
        Command::Import(import) => import.run(&location, output),
        Command::Backup(backup) => backup.run(&location, output),
        Command::Delete(delete) => delete.run(&location, output),
        Command::Purge => store::purge(&location, output),
        Command::Sources(sources) => sources.run(&location, output),
        #[cfg(feature = "models")]
        Command::Embed(embed) => embed.run(&location, output),
        #[cfg(feature = "models")]
        Command::Models(command) => command.run(&location, output),
        Command::Stats => store::stats(&location, output),
        Command::Mcp(mcp) => mcp.run(location),
    }
}
