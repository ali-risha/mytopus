//! Claude Code. Documentation: <https://code.claude.com/docs/en/claude-directory>, and the pages
//! `mcp`, `hooks`, `memory`, `skills` and `settings` next to it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::super::agent::Agent;
use super::super::copies::{Folder, Skills};
use super::super::edit::{Format, Settings, Step, What};
use super::super::find::{Note, sections, text};
use super::super::folders::{inside, matching, setting, split};
use super::super::hooks::{Hook, Runner};
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::{Limits, Machine};

pub(super) static AGENT: Agent = Agent {
    id: "claude-code",
    name: "Claude Code",
    folder: |machine| machine.dir("CLAUDE_CONFIG_DIR", ".claude"),
    signs: |machine| vec![state_file(machine)],
    // The documentation recommends less than 200 lines for the whole file.
    limits: Limits {
        bytes: 16_000,
        lines: 150,
    },
    text: Some(Text {
        files: &["CLAUDE.md"],
        largest: 4 * 1024 * 1024,
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |machine, _| vec![state_file(machine)],
        which: Which::One,
        format: Format::Json,
        listing: Listing::Section("mcpServers"),
        local: |tool| json!({"type": "stdio", "command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"type": "http", "url": tool.url, "headers": tool.headers})),
        reserved: &["workspace", "claude-in-chrome", "computer-use"],
        longest_name: 40,
    }),
    hook: Some(Hook {
        file: "settings.json",
        format: Format::Json,
        list: &["hooks", "SessionStart"],
        grouped: true,
        version: None,
        // Since version 2.1.139.
        runner: Runner::Program,
        entry: |start| json!({"type": "command", "command": start.program, "args": start.args, "timeout": 30}),
        output: start_note,
    }),
    skills: Some(Skills {
        folder: Folder::Own("skills"),
        also: &[],
        deep: false,
        built_in: None,
    }),
    rules: &["rules/**/*.md"],
    extras: &[
        "agents/**/*.md",
        "commands/**/*.md",
        "output-styles/*.md",
        // They only run when the person types their name.
        "workflows/*.js",
        "themes/*.json",
        "keybindings.json",
    ],
    memories,
    ..Agent::EMPTY
};

/// Codex reads the same format.
pub(super) fn start_note(text: &str) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": text}})
}

/// The file with the tool connections. It also holds the login, so nothing but the connections is
/// ever taken out of it.
fn state_file(machine: &Machine) -> PathBuf {
    let moved = machine.var("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let folder = moved.filter(|folder| folder.is_absolute());
    folder
        .unwrap_or_else(|| machine.home.clone())
        .join(".claude.json")
}

/// Claude Code notes what it learns in one folder per project. Subagents have folders of their own.
fn memories(folder: &Path, machine: &Machine) -> Vec<Note> {
    let projects = inside(&folder.join("projects")).into_iter();
    let mut places: Vec<PathBuf> = projects.map(|project| project.join("memory")).collect();
    places.extend(chosen_place(folder, machine));
    places.extend(inside(&folder.join("agent-memory")));
    places.iter().flat_map(|place| notes(place)).collect()
}

/// The folder that the person chose for the memories in the settings. It has to look like one,
/// because the setting could name any folder.
fn chosen_place(folder: &Path, machine: &Machine) -> Option<PathBuf> {
    let settings = text(&folder.join("settings.json"))?;
    let settings = Settings::open(Format::Json, Some(settings.as_bytes()), &[]).ok()?;
    let place = settings.get(&[Step::Key("autoMemoryDirectory")]).ok()??;
    let What::Text(place) = &place.what else {
        return None;
    };
    let place = match place.strip_prefix("~/") {
        Some(rest) => machine.home.join(rest),
        None => PathBuf::from(place),
    };
    (place.is_absolute() && place.join("MEMORY.md").is_file()).then_some(place)
}

/// One folder with memories: a file for each, and an index that names them all.
fn notes(place: &Path) -> Vec<Note> {
    let files = matching(place, "**/*.md");
    let names: BTreeSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    let read = |(name, path): &(String, PathBuf)| {
        let Some(text) = text(path) else {
            return Vec::new();
        };
        if name == "MEMORY.md" {
            return sections(path, &without_index(&text, &names));
        }
        let (settings, rest) = split(&text);
        let Some(settings) = settings else {
            return sections(path, &text);
        };
        let name = || setting(&settings, "name").map(|name| name.replace(['-', '_'], " "));
        let about = setting(&settings, "description").or_else(name);
        vec![Note::new(path, &about.unwrap_or_default(), rest)]
    };
    files.iter().flat_map(read).collect()
}

/// Leaves out the lines that only point to one of the other files.
fn without_index(text: &str, names: &BTreeSet<&str>) -> String {
    let points = |line: &str| {
        let target = line
            .split_once("](")
            .and_then(|(_, rest)| rest.split_once(')'));
        target.is_some_and(|(name, _)| names.contains(name.trim_start_matches("./")))
    };
    let lines: Vec<&str> = text.lines().filter(|line| !points(line)).collect();
    lines.join("\n")
}
