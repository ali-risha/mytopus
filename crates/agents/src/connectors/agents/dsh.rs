//! DeepSeek Harness. Documentation: <https://github.com/deepseek-ai/deepseek-harness>, the file
//! `docs/user/guide/mcp-memory.md` and the `README.md` files of the packages.

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::project::Project;
use super::super::skills::{Folder, Skills};
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::Limits;

pub(super) static AGENT: Agent = Agent {
    id: "dsh",
    name: "DeepSeek Harness",
    folder: |machine| machine.dir("DSH_HOME", ".dsh"),
    limits: Limits {
        bytes: 16_000,
        lines: 150,
    },
    text: Some(Text {
        files: &["AGENTS.md"],
        largest: 64 * 1024,
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("cordis.patch.yml")],
        which: Which::One,
        format: Format::Yaml,
        listing: Listing::Additions,
        local: |tool| {
            json!({
                "serverName": tool.name, "transport": "stdio", "command": tool.command,
                "args": tool.args, "env": tool.env,
            })
        },
        web: Some(|tool| {
            json!({
                "serverName": tool.name, "transport": "streamable-http", "url": tool.url,
                "headers": tool.headers,
            })
        }),
        reserved: &[],
        longest_name: 32,
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &["skills"],
        ..Skills::SIMPLE
    }),
    notes: &[
        "DeepSeek Harness can't show your open tasks when a chat starts. You can ask it for them.",
    ],
    project: Project {
        instructions: &["AGENTS.md"],
        ..Project::NOTHING
    },
    ..Agent::EMPTY
};
