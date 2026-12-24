//! `memoryd mcp`: the store as tools of a Model Context Protocol server.

mod parameters;
mod server;

use std::error::Error;
use std::sync::Arc;

use clap::Args;
use memoryd::Store;
use rmcp::ServiceExt;
use rmcp::service::ServerInitializeError;

use crate::failure::{Failure, warn};
use crate::store::{Location, close};
use server::Server;

/// Serve the store to an MCP client over stdin and stdout
///
/// Runs until stdin is closed. Creates the store if it does not exist, except with --read-only.
#[derive(Args)]
pub struct Mcp {
    /// Offer only the tools that do not change the store
    #[arg(long)]
    read_only: bool,
}

impl Mcp {
    pub fn run(&self, location: &Location) -> Result<(), Failure> {
        let store = if self.read_only {
            location.open()?
        } else {
            location.open_or_create()?
        };
        warn(&format!("serving {}", location.absolute().display()));
        let store = Arc::new(store);
        let result = self.serve(Arc::clone(&store));
        match Arc::into_inner(store) {
            Some(store) => close(store, result),
            None => result,
        }
    }

    /// Returns when the connection has ended and no call is running any more.
    fn serve(&self, store: Arc<Store>) -> Result<(), Failure> {
        let server = Server::new(store, self.read_only);
        // The runtime only moves messages; the store works on the threads of `spawn_blocking`. Dropping the runtime
        // waits for calls that are still running.
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| Failure::file("runtime", &error))?
            .block_on(serve(server))
            .map_err(|error| Failure::Failed(format!("the MCP connection failed: {error}")))
    }
}

async fn serve(server: Server) -> Result<(), Box<dyn Error>> {
    let stdio = (tokio::io::stdin(), tokio::io::stdout());
    let running = match server.serve(stdio).await {
        Ok(running) => running,
        // The client left before it sent a request.
        Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    running.waiting().await?;
    Ok(())
}
