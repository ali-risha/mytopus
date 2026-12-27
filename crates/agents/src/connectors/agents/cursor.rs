//! The app Grok Build, which was called Cursor until the end of November 2026. It still uses the
//! folders of Cursor. Documentation: <https://cursor.com/docs>, pages `mcp`, `hooks`, `skills` and
//! `subagents`. The program for the terminal is another agent, see `grok.rs`.

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::hooks::{Hook, Runner};
use super::super::project::Project;
use super::super::skills::{Folder, Skills};
use super::super::tools::{Listing, Tools, Which};

pub(super) static AGENT: Agent = Agent {
    id: "cursor",
    name: "Grok Build (Cursor)",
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
        ..Skills::SIMPLE
    }),
    extras: &["agents/*.md"],
    notes: &[
        "Grok Build keeps your personal rules inside the app, so Mytopus can't add your \
         instructions there. It can look them up with the Mytopus tools.",
        // The file for it, `permissions.json`, would replace the person's whole list in the app.
        "Grok Build asks you before it uses Mytopus. If you don't want that, add mytopus:* to the \
         list of allowed tools in the settings of the app.",
    ],
    project: Project {
        instructions: &["AGENTS.md"],
        rules: &[".cursor/rules/**/*.mdc"],
        skills: &[".cursor/skills", ".agents/skills"],
        ..Project::NOTHING
    },
    ..Agent::EMPTY
};
