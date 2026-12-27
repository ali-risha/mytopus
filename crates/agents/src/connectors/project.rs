//! What lies for an agent in the folder of a project: instructions, rules, skills and commands.
//! They only count for work there.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::agent::Agent;
use super::commands::{as_skill, commands};
use super::copies::LARGEST_EXTRA;
use super::find::{content, instructions, read_skill, rule};
use super::folders::{folders_like, matching, skill_folders};
use crate::{Found, FoundItem, Machine, Source};

/// More files than this for one kind are not looked at.
const MOST_FILES: usize = 1_000;

/// Where an agent looks in the folder of a project. All names start there. Never a file that is
/// meant for this person alone, such as `CLAUDE.local.md`.
pub(crate) struct Project {
    /// Files with instructions.
    pub instructions: &'static [&'static str],
    /// Files with rules, as patterns. Only those that always count are used.
    pub rules: &'static [&'static str],
    /// Folders with skills.
    pub skills: &'static [&'static str],
    /// Ready-made commands, as patterns.
    pub commands: &'static [&'static str],
}

impl Project {
    /// An agent that reads nothing there, to start from.
    pub const NOTHING: Self = Self {
        instructions: &[],
        rules: &[],
        skills: &[],
        commands: &[],
    };
}

pub(crate) fn find(agent: &'static Agent, machine: &Machine, project: &Path) -> Vec<Found> {
    let table = &agent.project;
    // The home folder is not a project. What is in there counts everywhere, and some of it can
    // come from Mytopus.
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if !project.is_absolute() || real(&machine.home).starts_with(real(project)) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut push = |origin: &Path, what: FoundItem| {
        found.push(Found {
            origin: origin.to_owned(),
            from: Source::Project(project.to_owned()),
            what,
        });
    };
    // For Windows and Mac, `AGENTS.md` and `Agents.md` are the same file.
    let mut seen = BTreeSet::new();
    for (patterns, read) in [
        (table.instructions, instructions as fn(&Path) -> _),
        (table.rules, rule),
    ] {
        let files = patterns.iter().flat_map(|name| matching(project, name));
        for (_, path) in files.take(MOST_FILES) {
            if !seen.insert(real(&path)) {
                continue;
            }
            if let Some(text) = read(&path).filter(|text| !only_points(text)) {
                push(&path, FoundItem::Instructions { text });
            }
        }
    }
    let folders = table.skills.iter();
    let folders = folders.flat_map(|name| folders_like(project, name));
    let skills = folders.flat_map(|folder| skill_folders(&folder, false, false));
    for path in skills.take(MOST_FILES) {
        if let Some(skill) = read_skill(&path, &BTreeMap::new()) {
            push(&path, FoundItem::Skill(skill));
        }
    }
    for (path, name) in commands(project, table.commands)
        .into_iter()
        .take(MOST_FILES)
    {
        let data = content(&path, LARGEST_EXTRA);
        if let Some(skill) = data.and_then(|data| as_skill(&name, &data)) {
            push(&path, FoundItem::Skill(skill));
        }
    }
    found
}

/// Whether a text says nothing itself and only names other files, such as `@AGENTS.md`.
fn only_points(text: &str) -> bool {
    text.lines().map(str::trim).all(|line| {
        let file = line.strip_prefix('@');
        line.is_empty() || file.is_some_and(|file| !file.contains(char::is_whitespace))
    })
}
