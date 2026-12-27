//! Google Antigravity. Documentation: <https://antigravity.google/docs>, pages `mcp`, `hooks`,
//! `rules`, `skills` and `subagents`.

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::hooks::{Hook, Runner};
use super::super::project::Project;
use super::super::skills::{Skills, Whose};
use super::super::text::Text;
use super::super::tools::{Listing, OWN, Tools, Which};
use crate::Limits;

pub(super) static AGENT: Agent = Agent {
    id: "antigravity",
    name: "Antigravity",
    folder: |machine| machine.home.join(".gemini").join("config"),
    signs: |machine| {
        let folder = machine.home.join(".gemini");
        ["antigravity", "antigravity-cli"]
            .map(|name| folder.join(name))
            .into()
    },
    limits: Limits {
        bytes: 10_000,
        lines: 150,
    },
    text: Some(Text {
        files: &["AGENTS.md"],
        largest: 24_000,
        others: |machine, _| {
            let folder = machine.home.join(".gemini");
            ["GEMINI.md", "AGENTS.md", "config/GEMINI.md"]
                .map(|name| folder.join(name))
                .into()
        },
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("mcp_config.json")],
        which: Which::One,
        format: Format::Jsonc,
        listing: Listing::Section("mcpServers"),
        local: |tool| json!({"command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"serverUrl": tool.url, "headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    hook: Some(Hook {
        file: "hooks.json",
        format: Format::Jsonc,
        list: &[OWN, "SessionStart"],
        grouped: false,
        version: None,
        runner: Runner::CmdWithoutQuotes,
        entry: |start| json!({"type": "command", "command": start.line, "timeout": 30}),
        output: |text| json!({"injectSteps": [{"systemMessage": {"systemMessage": text}}]}),
    }),
    skills: Some(Skills {
        // The programs of the family have folders of their own. Next to the first one is `builtin`
        // with the skills that came with it.
        added: &[
            ("~/.gemini/antigravity-cli/skills", Whose::Person),
            ("~/.gemini/skills", Whose::Person),
            ("plugins/*", Whose::Plugin),
        ],
        ..Skills::SIMPLE
    }),
    rules: &["rules/*.md"],
    extras: &["agents/*.md", "agents/*/agent.md"],
    project: Project {
        instructions: &["AGENTS.md", "GEMINI.md"],
        rules: &[".agents/rules/*.md"],
        skills: &[".agents/skills"],
        ..Project::NOTHING
    },
    ..Agent::EMPTY
};
