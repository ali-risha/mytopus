//! The tools of the shared memory, as an MCP server on standard input and output.
//!
//! MCP is how agents talk to their tools: JSON messages, one per line. It is written by hand here,
//! because an agent starts this program with every chat. It has to be there at once, and nothing
//! that comes in may bring it down.

pub mod folder;
pub mod lines;
pub mod message;
pub mod server;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use mytopus_app::{Answer, App};

/// Works until the agent closes standard input. Without a `folder`, the agent is asked for it, and
/// if it doesn't know, it is the current one.
pub fn run(app: &App, agent: &str, folder: Option<PathBuf>) -> Answer<ExitCode> {
    // Whether the agent is connected and a brain exists shows with each request. So the agent
    // always gets a server that works, and the person reads there what is missing.
    app.start_working();
    let knows_folder = folder.is_some();
    let folder = folder.map(|folder| std::path::absolute(&folder).unwrap_or(folder));
    let folder = folder.or_else(|| std::env::current_dir().ok());
    let session = Arc::new(app.session(agent, None, folder));
    server::serve(io::stdin(), io::stdout(), session, knows_folder);
    app.stop();
    Ok(ExitCode::SUCCESS)
}
