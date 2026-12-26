//! Connecting agents. Each agent is a table in `agents/`, and the other modules work from these
//! tables: `text`, `tools`, `hooks` and `copies` compare what is there with what should be there,
//! `find` looks for what the agent already knows, and `apply` writes the result.

mod agent;
mod agents;
mod apply;
mod copies;
mod draft;
mod edit;
mod files;
mod find;
mod folders;
mod hooks;
mod logins;
pub mod secrets;
mod shared;
mod text;
mod tools;

pub use apply::{apply, backup_file};

use crate::Connector;

/// All agents that Mytopus can connect, in the order in which people should see them.
pub fn all() -> Vec<Box<dyn Connector>> {
    let connector = |agent| Box::new(agent) as Box<dyn Connector>;
    agents::ALL.into_iter().map(connector).collect()
}

pub fn by_id(id: &str) -> Option<Box<dyn Connector>> {
    Some(Box::new(agents::by_id(id)?))
}

/// What `mytopus hook <agent> session-start` has to print, so that the agent reads `context` at the
/// start of a chat. A text that is too long for the agent is cut after a whole line. `None` if
/// this agent has no start note.
pub fn hook_output(agent: &str, context: &str) -> Option<String> {
    let hook = agents::by_id(agent)?.hook.as_ref()?;
    Some(hooks::output(hook, context))
}
