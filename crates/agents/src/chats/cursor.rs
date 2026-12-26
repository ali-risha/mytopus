//! Chats of Cursor. Since the end of November 2026, its app is called Grok Build.
//!
//! There are four places, each with a format of its own, and a chat can be in several of them:
//!
//! 1. The newest app keeps one small database per chat ([`pieces`]). It copied older chats there.
//! 2. Before that, the app kept all chats in one large database ([`bubbles`]).
//! 3. The command line has one small database per chat ([`pieces`]).
//! 4. Both also write a shorter copy of each chat into a text file ([`transcripts`]).
//!
//! None of this is documented. What is known about it comes from open-source programs that read
//! these chats, above all `getagentseal/codeburn` and SpecStory, from answers in Cursor's forum,
//! and from the description of Cursor's own messages in the package `@pi-stef/cursor`.

mod bubbles;
mod pieces;
mod tools;
mod transcripts;

use std::collections::HashSet;
use std::path::PathBuf;

use mytopus_core::chat::Chat;

use super::files;
use crate::{AgentError, ChatReader, ChatRef, Machine};

pub struct Cursor;

const AGENT: &str = "cursor";

/// What is in one of the places.
#[derive(Default)]
struct Found {
    chats: Vec<ChatRef>,
    /// Ids of chats that one agent had with another. Another place may not know that.
    subagents: Vec<String>,
}

impl ChatReader for Cursor {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let folders = folders(machine);
        // The most complete copy of a chat comes first.
        let mut places: Vec<_> = hosts(machine)
            .iter()
            .map(|host| pieces::list_app(host))
            .collect();
        places.push(bubbles::list(&app(machine)));
        places.extend(folders.iter().map(|base| pieces::list_command_line(base)));
        places.extend(folders.iter().map(|base| transcripts::list(base)));

        let mut subagents = HashSet::new();
        let mut found = Vec::new();
        for place in places {
            found.push(match place {
                Ok(place) => {
                    subagents.extend(place.subagents);
                    Ok(place.chats)
                }
                // The app may just be busy. The other places must not stand in for this one then,
                // because their copies can be older, and they know less about subagents.
                Err(error @ AgentError::Io { .. }) => return Err(error),
                Err(error) => Err(error),
            });
        }
        let mut chats = files::gather(found)?;
        chats.retain(|chat| !subagents.contains(&chat.session));
        Ok(chats)
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let mut bases = hosts(machine);
        bases.push(app(machine));
        bases.extend(folders(machine));
        let base = bases
            .iter()
            .find(|base| chat.path.starts_with(base))
            .ok_or_else(|| files::unknown(&chat.path, "it is not in the agent's folder"))?;
        let name = chat.path.file_name().unwrap_or_default();
        if name == bubbles::DATABASE {
            bubbles::read(base, chat)
        } else if name == pieces::APP || name == pieces::COMMAND_LINE {
            pieces::read(base, chat)
        } else {
            transcripts::read(base, chat)
        }
    }
}

/// Where the newest app keeps its chats. The folder had two other names before.
fn hosts(machine: &Machine) -> Vec<PathBuf> {
    let usual = machine.home.join(".grok");
    unique([
        machine.dir("GROK_HOME", ".grok").join("agent-host-daemon"),
        usual.join("agent-host-daemon"),
        machine.home.join(".cursor-agents"),
        machine.home.join(".molten-glass"),
    ])
}

/// Where the app keeps its settings, and the large database.
fn app(machine: &Machine) -> PathBuf {
    machine.app_config().join("Cursor")
}

/// Where the command line keeps its chats, and both keep the text files.
fn folders(machine: &Machine) -> Vec<PathBuf> {
    let usual = machine.home.join(".cursor");
    let moved = match machine.var("XDG_CONFIG_HOME") {
        Some(_) => machine.dir("XDG_CONFIG_HOME", ".config").join("cursor"),
        None => usual.clone(),
    };
    unique([
        machine.dir("CURSOR_DATA_DIR", ".cursor"),
        machine.dir("CURSOR_CONFIG_DIR", ".cursor"),
        moved,
        usual,
    ])
}

fn unique<const N: usize>(paths: [PathBuf; N]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let paths = paths.into_iter();
    paths.filter(|path| seen.insert(path.clone())).collect()
}
