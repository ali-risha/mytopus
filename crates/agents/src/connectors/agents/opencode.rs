//! OpenCode. Documentation: <https://opencode.ai/docs>, pages `config`, `mcp-servers`, `rules`,
//! `skills`, `agents`, `commands` and `themes`.

use serde_json::json;

use super::super::agent::Agent;
use super::super::copies::{Folder, Skills};
use super::super::edit::Format;
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::Limits;

pub(super) static AGENT: Agent = Agent {
    id: "opencode",
    name: "OpenCode",
    folder: |machine| machine.dir("XDG_CONFIG_HOME", ".config").join("opencode"),
    signs: |machine| {
        vec![
            machine
                .dir("XDG_DATA_HOME", ".local/share")
                .join("opencode"),
        ]
    },
    limits: Limits {
        bytes: 12_000,
        lines: 150,
    },
    text: Some(Text {
        files: &["AGENTS.md"],
        instead: Some(|machine| machine.home.join(".claude").join("CLAUDE.md")),
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| {
            ["opencode.json", "opencode.jsonc"]
                .map(|name| folder.join(name))
                .into()
        },
        which: Which::One,
        format: Format::Jsonc,
        listing: Listing::Section("mcp"),
        local: |tool| {
            let command: Vec<&str> = std::iter::once(tool.command)
                .chain(tool.args.iter().map(String::as_str))
                .collect();
            json!({"type": "local", "command": command, "environment": tool.env})
        },
        web: Some(|tool| json!({"type": "remote", "url": tool.url, "headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &["skills", "~/.claude/skills"],
        deep: false,
        built_in: None,
    }),
    // Files in `plugins` run on their own, so they never move.
    extras: &["agents/**/*.md", "commands/**/*.md", "themes/*.json"],
    notes: &["OpenCode can't show your open tasks when a chat starts. You can ask it for them."],
    ..Agent::EMPTY
};
