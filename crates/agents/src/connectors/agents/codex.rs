//! Codex. Documentation: <https://learn.chatgpt.com/docs>, pages `extend/mcp`, `hooks`,
//! `build-skills` and `agent-configuration/agents-md`. Source: <https://github.com/openai/codex>.

use std::path::Path;

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::find::{Note, sections, text};
use super::super::hooks::{Hook, Runner};
use super::super::permission::{Entry, Permission};
use super::super::project::Project;
use super::super::skills::{Folder, Skills};
use super::super::text::Text;
use super::super::tools::{Listing, OWN, Tools, Which};
use super::claude_code::start_note;
use crate::{Limits, Machine};

pub(super) static AGENT: Agent = Agent {
    id: "codex",
    name: "Codex",
    folder: |machine| machine.dir("CODEX_HOME", ".codex"),
    limits: Limits {
        bytes: 8_000,
        lines: 120,
    },
    text: Some(Text {
        files: &["AGENTS.override.md", "AGENTS.md"],
        // For this file and those of the project together.
        largest: 32 * 1024,
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("config.toml")],
        which: Which::One,
        format: Format::Toml,
        listing: Listing::Section("mcp_servers"),
        local: |tool| json!({"command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"url": tool.url, "http_headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    hook: Some(Hook {
        file: "hooks.json",
        format: Format::Json,
        list: &["hooks", "SessionStart"],
        grouped: true,
        version: None,
        runner: Runner::Cmd,
        entry: |start| json!({"type": "command", "command": start.line, "timeout": 30}),
        output: start_note,
    }),
    // Next to the program and its arguments, in the table of our connection.
    permission: Some(Permission {
        file: |_, folder| Some(folder.join("config.toml")),
        format: Format::Toml,
        place: &["mcp_servers", OWN, "default_tools_approval_mode"],
        entry: Entry::Value("approve"),
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &["skills"],
        ..Skills::SIMPLE
    }),
    // Files in `rules` allow commands without asking, so they never move.
    extras: &["agents/*.toml", "prompts/*.md"],
    commands: &["prompts/*.md"],
    memories,
    notes: &[
        "Codex asks once whether you trust the start note. Type /hooks in Codex and allow it. \
         Without that, Codex does not read it.",
    ],
    project: Project {
        instructions: &["AGENTS.md"],
        skills: &[".agents/skills"],
        ..Project::NOTHING
    },
    ..Agent::EMPTY
};

fn memories(folder: &Path, _: &Machine) -> Vec<Note> {
    let read = |name: &str| {
        let path = folder.join(name).join("MEMORY.md");
        let notes = sections(&path, &text(&path)?);
        (!notes.is_empty()).then_some(notes)
    };
    // The older folder can still be there after an update.
    let notes = ["memories_v2", "memories"].into_iter().find_map(read);
    notes.unwrap_or_default()
}
