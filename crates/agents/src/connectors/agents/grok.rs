//! Grok Build in the terminal, the program `grok`. Documentation: <https://docs.grok.com> and the
//! user guide in <https://github.com/xai-org/grok-build>. The app of the same name was called Cursor
//! before, and it is in `cursor.rs`.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::find::{Note, remembered};
use super::super::folders::matching;
use super::super::permission::{Entry, Permission};
use super::super::project::Project;
use super::super::skills::{Folder, Skills, Whose};
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::{Limits, Machine};

/// Grok reads all files in this folder, so ours is a file of its own.
const OWN_RULE: &str = "rules/mytopus.md";

pub(super) static AGENT: Agent = Agent {
    id: "grok",
    name: "Grok Build in the terminal",
    folder: |machine| machine.dir("GROK_HOME", ".grok"),
    // The app keeps its chats there, also if the program for the terminal is not installed.
    of_others: &["agent-host-daemon"],
    limits: Limits {
        bytes: 12_000,
        lines: 150,
    },
    text: Some(Text {
        files: &[OWN_RULE],
        others: other_rules,
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("config.toml")],
        which: Which::One,
        format: Format::Toml,
        listing: Listing::Section("mcp_servers"),
        local: |tool| json!({"command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"url": tool.url, "headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    permission: Some(Permission {
        file: |_, folder| Some(folder.join("config.toml")),
        format: Format::Toml,
        place: &["permission", "allow"],
        entry: Entry::Item(|name| format!("MCPTool({name}__*)")),
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        // Those that came with it are in `bundled/skills`.
        also: &["skills", "~/.claude/skills", "~/.cursor/skills"],
        added: &[("plugins/*", Whose::Plugin)],
        ..Skills::SIMPLE
    }),
    extras: &["agents/*.md", "commands/*.md"],
    commands: &["commands/*.md"],
    memories,
    notes: &[
        "Grok Build in the terminal can't show your open tasks when a chat starts. You can ask it \
         for them.",
        "Grok Build in the terminal also reads the instructions of Claude Code. If you connect \
         both, it gets the Mytopus text twice. That does no harm.",
    ],
    project: Project {
        instructions: &[
            "AGENTS.md",
            "Agents.md",
            "AGENT.md",
            "CLAUDE.md",
            "Claude.md",
        ],
        rules: &[
            ".grok/rules/*.md",
            ".claude/rules/*.md",
            ".cursor/rules/*.md",
        ],
        skills: &[
            ".grok/skills",
            ".agents/skills",
            ".claude/skills",
            ".cursor/skills",
        ],
        commands: &[".grok/commands/*.md"],
    },
    ..Agent::EMPTY
};

/// The person's own rules. They count in every chat, whatever the settings at their top say.
fn other_rules(_: &Machine, folder: &Path) -> Vec<PathBuf> {
    let rules = matching(folder, "rules/*.md").into_iter();
    let others = rules.filter(|(name, _)| !name.eq_ignore_ascii_case(OWN_RULE));
    others.map(|(_, path)| path).collect()
}

/// The older memory is one file, and the newer one has a file for each topic. What is next to them
/// is not finished yet.
fn memories(folder: &Path, _: &Machine) -> Vec<Note> {
    let places = ["memory/MEMORY.md", "memory-v2/topics/*.md"];
    let files = places.iter().flat_map(|place| matching(folder, place));
    let files: Vec<PathBuf> = files.map(|(_, path)| path).collect();
    remembered(&files)
}
