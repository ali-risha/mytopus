//! Cursor. Documentation: <https://cursor.com/docs>, pages `mcp`, `hooks`, `skills` and
//! `subagents`.

use serde_json::json;

use super::super::agent::Agent;
use super::super::copies::{Folder, Skills};
use super::super::edit::Format;
use super::super::hooks::{Hook, Runner};
use super::super::tools::{Listing, Tools, Which};

pub(super) static AGENT: Agent = Agent {
    id: "cursor",
    name: "Cursor",
    folder: |machine| machine.home.join(".cursor"),
    signs: |machine| vec![machine.app_config().join("Cursor")],
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("mcp.json")],
        which: Which::One,
        format: Format::Jsonc,
        listing: Listing::Section("mcpServers"),
        local: |tool| json!({"type": "stdio", "command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"url": tool.url, "headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    hook: Some(Hook {
        file: "hooks.json",
        format: Format::Jsonc,
        list: &["hooks", "sessionStart"],
        grouped: false,
        version: Some(1),
        runner: Runner::PowerShell,
        entry: |start| json!({"command": start.line, "type": "command", "timeout": 30}),
        output: |text| json!({"additional_context": text}),
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &["skills", "~/.claude/skills", "~/.codex/skills"],
        deep: false,
        built_in: None,
    }),
    extras: &["agents/*.md"],
    notes: &[
        "Cursor keeps your personal rules inside the app, so Mytopus can't add your instructions \
         there. Cursor can look them up with the Mytopus tools.",
    ],
    ..Agent::EMPTY
};
