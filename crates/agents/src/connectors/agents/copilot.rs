//! GitHub Copilot CLI. Documentation: <https://docs.github.com/en/copilot>, the pages below
//! `how-tos/copilot-cli/customize-copilot`, `reference/hooks-reference` and
//! `reference/copilot-cli-reference/cli-config-dir-reference`.

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::hooks::{Hook, Runner};
use super::super::project::Project;
use super::super::skills::{Folder, Skills, Whose};
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::Limits;

pub(super) static AGENT: Agent = Agent {
    id: "copilot",
    name: "GitHub Copilot",
    folder: |machine| machine.dir("COPILOT_HOME", ".copilot"),
    limits: Limits {
        bytes: 12_000,
        lines: 150,
    },
    text: Some(Text {
        files: &["copilot-instructions.md"],
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("mcp-config.json")],
        which: Which::One,
        format: Format::Json,
        listing: Listing::Section("mcpServers"),
        local: |tool| {
            json!({
                "type": "local", "command": tool.command, "args": tool.args, "env": tool.env,
                "tools": ["*"],
            })
        },
        web: Some(
            |tool| json!({"type": "http", "url": tool.url, "headers": tool.headers, "tools": ["*"]}),
        ),
        reserved: &[],
        longest_name: 40,
    }),
    hook: Some(Hook {
        // Copilot reads all files in this folder, so ours is a file of its own.
        file: "hooks/mytopus.json",
        format: Format::Json,
        list: &["hooks", "sessionStart"],
        grouped: false,
        version: Some(1),
        runner: Runner::PowerShell,
        entry: |start| match start.windows {
            true => json!({"type": "command", "powershell": start.line, "timeoutSec": 30}),
            false => json!({"type": "command", "bash": start.line, "timeoutSec": 30}),
        },
        output: |text| json!({"additionalContext": text}),
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &["skills"],
        // Those that were not installed from a list of plugins are in `_direct`.
        added: &[("installed-plugins/*/*", Whose::Plugin)],
        ..Skills::SIMPLE
    }),
    notes: &[
        "GitHub Copilot asks you before it uses Mytopus. At its first question, you can allow it \
         for the folder that you work in, so that it does not ask there again.",
    ],
    rules: &["instructions/**/*.instructions.md"],
    extras: &["agents/*.agent.md"],
    project: Project {
        instructions: &["AGENTS.md", ".github/copilot-instructions.md"],
        rules: &[".github/instructions/**/*.instructions.md"],
        skills: &[".github/skills", ".agents/skills"],
        ..Project::NOTHING
    },
    ..Agent::EMPTY
};
