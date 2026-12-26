//! Readers that turn each agent's own chat files into [`mytopus_core::chat::Chat`].
//!
//! All of them follow the same rules:
//!
//! * They only read, and never follow a link inside an agent's folder.
//! * The files can be huge, damaged or made by an attacker, and an agent may be writing to them
//!   right now. So everything has a limit, and what is not understood is skipped.
//! * It must always be right who said what. If that is not certain, a message is left out.
//! * Left out are also: hidden reasoning, instructions and reminders that agent programs add,
//!   the chats of subagents, and pictures and other files.

mod antigravity;
mod builder;
mod claude_code;
mod codex;
mod copilot;
mod cursor;
mod database;
mod dsh;
mod files;
mod hermes;
mod lines;
mod opencode;
mod protobuf;
mod text;
mod time;

use crate::ChatReader;

/// A reader for every agent that Mytopus knows.
pub fn all() -> Vec<Box<dyn ChatReader>> {
    vec![
        Box::new(claude_code::ClaudeCode),
        Box::new(codex::Codex),
        Box::new(antigravity::Antigravity),
        Box::new(hermes::Hermes),
        Box::new(dsh::Dsh),
        Box::new(copilot::Copilot),
        Box::new(cursor::Cursor),
        Box::new(opencode::OpenCode),
    ]
}

/// The reader for one agent, by the agent's id such as `claude-code`.
pub fn by_agent(agent: &str) -> Option<Box<dyn ChatReader>> {
    all().into_iter().find(|reader| reader.agent() == agent)
}
