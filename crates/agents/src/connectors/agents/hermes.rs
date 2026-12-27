//! Hermes Agent. Documentation: <https://hermesagent.com/docs/user-guide/features/mcp>, and the
//! pages `skills` and `skins` next to it. Source: <https://github.com/NousResearch/hermes-agent>.

use std::path::Path;

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::find::{Note, text};
use super::super::project::Project;
use super::super::skills::{Folder, Skills};
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::{Limits, Machine, Os};

pub(super) static AGENT: Agent = Agent {
    id: "hermes",
    name: "Hermes",
    folder: |machine| match (machine.var("HERMES_HOME"), machine.os) {
        (None, Os::Windows) => machine.app_data().join("hermes"),
        _ => machine.dir("HERMES_HOME", ".hermes"),
    },
    limits: Limits {
        bytes: 6_000,
        lines: 100,
    },
    text: Some(Text {
        files: &["SOUL.md"],
        largest: 20_000,
        never_new: Some(
            "Hermes has a character of its own as long as its file SOUL.md is empty, so Mytopus \
             left that file alone. Hermes can look up your instructions with the Mytopus tools.",
        ),
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("config.yaml")],
        which: Which::One,
        format: Format::Yaml,
        listing: Listing::Section("mcp_servers"),
        local: |tool| json!({"command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"url": tool.url, "headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    skills: Some(Skills {
        // Hermes sorts skills into groups, so ours are a group of their own.
        folder: Folder::Own("skills/mytopus"),
        also: &["skills"],
        list_of_built_in: Some("skills/.bundled_manifest"),
        ..Skills::SIMPLE
    }),
    extras: &["skins/*.yaml"],
    memories,
    notes: &[
        "After connecting, close Hermes and start it again.",
        "Hermes can't show your open tasks when a chat starts. You can ask it for them.",
    ],
    project: Project {
        instructions: &["AGENTS.md"],
        ..Project::NOTHING
    },
    ..Agent::EMPTY
};

/// Two files, with a line that holds only `§` between the entries.
fn memories(folder: &Path, _: &Machine) -> Vec<Note> {
    let mut notes = Vec::new();
    for name in ["USER.md", "MEMORY.md"] {
        let path = folder.join("memories").join(name);
        let text = text(&path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let entries = lines.split(|line| line.trim() == "§");
        notes.extend(entries.map(|lines| Note::new(&path, "", &lines.join("\n"))));
    }
    notes
}
