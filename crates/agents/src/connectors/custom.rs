//! An agent that Mytopus does not know: a name and a folder that the person chose. It works like
//! all others, with a table that fits as many agents as possible.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::agent::Agent;
use super::find::{self, Note, remembered};
use super::folders::{Entry, Walk, has_skill, is_storage, name_from};
use super::instructions;
use super::skills::{Place, Skills};
use super::text::Text;
use crate::{
    AgentError, Connector, Detected, Found, Limits, Machine, Plan, Record, Reworded, Source, Wanted,
};

/// Files with instructions that Mytopus can add its part to.
const INSTRUCTIONS: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    "RULES.md",
    "instructions.md",
];
/// Files with instructions that it only reads.
const MORE_INSTRUCTIONS: [&str; 2] = ["SOUL.md", ".cursorrules"];
/// How deep such files can be, counting the folder of the agent as the first level.
const DEEPEST_INSTRUCTIONS: usize = 3;
/// More files with memories are not looked at. Somebody may have a whole library in there.
const MOST_MEMORIES: usize = 1_000;

/// An agent in a folder that the person chose. `id` has to be a different one for each agent.
pub fn custom(id: &str, name: &str, folder: PathBuf) -> Box<dyn Connector> {
    let agent = table(id, name);
    Box::new(Custom { agent, folder })
}

struct Custom {
    agent: &'static Agent,
    folder: PathBuf,
}

/// The table for an agent with this id and name. Tables stay in memory for good, like those of the
/// other agents, so there is only one for each id and name, however often the app asks.
fn table(id: &str, name: &str) -> &'static Agent {
    static TABLES: Mutex<BTreeMap<(String, String), &'static Agent>> = Mutex::new(BTreeMap::new());
    let mut tables = TABLES.lock().unwrap_or_else(PoisonError::into_inner);
    let key = (id.to_owned(), name.to_owned());
    tables.entry(key).or_insert_with(|| {
        Box::leak(Box::new(Agent {
            id: String::leak(id.to_owned()),
            name: String::leak(name.to_owned()),
            limits: Limits {
                bytes: 8_000,
                lines: 120,
            },
            text: Some(Text {
                files: INSTRUCTIONS,
                largest: 32 * 1024,
                first: true,
                others: |_, folder| more_instructions(folder),
                ..Text::SIMPLE
            }),
            skills: Some(Skills {
                more: |_, folder| skills(folder),
                ..Skills::SIMPLE
            }),
            commands: &["commands/**/*.md", "prompts/*.md"],
            memories: |folder, _| memories(folder),
            notes: &[
                "Mytopus does not know this agent, so it only adds your instructions and skills. \
                 The Mytopus tools have to be added in the agent itself.",
            ],
            ..Agent::EMPTY
        }))
    })
}

impl Custom {
    /// The app keeps the real place of the folder. If there is a link on the way now, somebody has
    /// put it there later, and it leads to something that the person did not choose.
    fn check(&self) -> Result<(), AgentError> {
        let is_link = |path: &&Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
        match self.folder.ancestors().find(is_link) {
            Some(link) => Err(AgentError::Link(link.to_owned())),
            None => Ok(()),
        }
    }
}

impl Connector for Custom {
    fn id(&self) -> &'static str {
        self.agent.id
    }

    fn name(&self) -> &'static str {
        self.agent.name
    }

    fn limits(&self) -> Limits {
        self.agent.limits
    }

    fn detect(&self, machine: &Machine) -> Detected {
        Detected {
            installed: self.check().is_ok() && self.folder.is_dir(),
            folder: Some(self.folder.clone()),
            ..self.agent.detect(machine)
        }
    }

    fn plan(&self, machine: &Machine, wanted: &Wanted, last: &Record) -> Result<Plan, AgentError> {
        self.check()?;
        let folder = self.folder.clone();
        self.agent.compare(machine, folder, Some(wanted), last)
    }

    fn plan_removal(&self, machine: &Machine, last: &Record) -> Result<Plan, AgentError> {
        if let Err(error) = self.check() {
            // The person can still disconnect it.
            return Ok(Plan {
                notes: vec![error.to_string()],
                ..Plan::default()
            });
        }
        let folder = self.folder.clone();
        self.agent.compare(machine, folder, None, last)
    }

    fn find(&self, machine: &Machine, last: &Record) -> Result<Vec<Found>, AgentError> {
        self.check()?;
        Ok(find::find(self.agent, machine, &self.folder, last))
    }

    fn can_reword(&self, machine: &Machine, path: &Path, reworded: &Reworded) -> bool {
        let new = instructions::new_content(self.agent, machine, &self.folder, path, reworded);
        self.check().is_ok() && new.is_some()
    }
}

/// Everything in the folder of the agent.
fn look_through(folder: &Path, walk: Walk) -> Vec<Entry> {
    walk.closed(|name| is_storage(name) || is_private(name))
        .through(folder)
}

/// Folders that are only there for logins.
fn is_private(name: &str) -> bool {
    let names = ["auth", "credentials", "keys", "secrets", "tokens"];
    names.iter().any(|other| name.eq_ignore_ascii_case(other))
}

/// The skills in all folders of the agent.
fn skills(folder: &Path) -> Vec<Place> {
    let entries = look_through(folder, Walk::deep()).into_iter();
    entries
        .filter(|entry| entry.is_folder && has_skill(&entry.path, false))
        .map(|entry| {
            // Somebody else can change what is in a project with a history.
            let from = plugin(folder, &entry.path).or_else(|| project(folder, &entry.path));
            let from = from.map_or(Source::Own, Source::Plugin);
            (entry.path, from)
        })
        .collect()
}

/// The name of the plugin that something belongs to: the folder in `plugins` or `extensions`.
fn plugin(folder: &Path, path: &Path) -> Option<String> {
    let name = name_from(folder, path)?;
    let mut names = name.split('/');
    names.find(|name| ["plugins", "extensions"].contains(name))?;
    names.next().map(Into::into)
}

fn has_history(folder: &Path) -> bool {
    folder.join(".git").exists()
}

/// The project with a Git folder of its own that something is in. It starts with a dot, so it is
/// never the same as the name of a plugin.
fn project(folder: &Path, path: &Path) -> Option<String> {
    let mut inside = path.ancestors().take_while(|above| *above != folder);
    let project = inside.find(|above| has_history(above))?;
    let place = project.strip_prefix(folder).ok()?.to_string_lossy();
    Some(format!("./{}", place.replace('\\', "/")))
}

/// The files that belong to the agent itself, and not to one of its skills or plugins, or to a
/// project that somebody else may have written.
fn own_files(folder: &Path, entries: Vec<Entry>) -> Vec<PathBuf> {
    let is_skill = |entry: &&Entry| entry.is_file && entry.path.ends_with("SKILL.md");
    let skills = entries.iter().filter(is_skill);
    let skills: BTreeSet<PathBuf> = skills
        .filter_map(|entry| entry.path.parent())
        .map(Into::into)
        .collect();
    let projects = entries
        .iter()
        .filter(|e| e.is_folder && has_history(&e.path));
    let projects: BTreeSet<PathBuf> = projects.map(|entry| entry.path.clone()).collect();
    let is_in_other = |path: &Path| {
        let mut folders = path.ancestors().take_while(|above| *above != folder);
        folders.any(|above| skills.contains(above) || projects.contains(above))
    };
    let files = entries.into_iter().filter(|entry| entry.is_file);
    files
        .map(|entry| entry.path)
        .filter(|path| !is_in_other(path) && plugin(folder, path).is_none())
        .collect()
}

fn more_instructions(folder: &Path) -> Vec<PathBuf> {
    let entries = look_through(folder, Walk::to(DEEPEST_INSTRUCTIONS));
    // Hidden files are not among the entries, so this one needs a look of its own.
    let near = |path: &PathBuf| {
        name_from(folder, path).is_some_and(|n| n.split('/').count() < DEEPEST_INSTRUCTIONS)
    };
    let folders = entries.iter().filter(|entry| entry.is_folder);
    let mut hidden: Vec<PathBuf> = folders.map(|entry| entry.path.clone()).collect();
    hidden.retain(near);
    hidden.push(folder.to_owned());
    let hidden = hidden.into_iter().map(|folder| Entry {
        path: folder.join(".cursorrules"),
        is_file: true,
        is_folder: false,
    });
    let hidden: Vec<Entry> = hidden.filter(|entry| entry.path.is_file()).collect();

    let mut files = own_files(folder, entries.into_iter().chain(hidden).collect());
    files.retain(|path| {
        // These are found without this search.
        let is_known =
            path.parent() == Some(folder) && INSTRUCTIONS.iter().any(|name| path.ends_with(name));
        is_instructions(path) && !is_known
    });
    files
}

fn is_instructions(path: &Path) -> bool {
    let names = INSTRUCTIONS.iter().chain(&MORE_INSTRUCTIONS);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    names.into_iter().any(|other| name == *other) || name.ends_with(".instructions.md")
}

fn memories(folder: &Path) -> Vec<Note> {
    let mut files = own_files(folder, look_through(folder, Walk::deep()));
    files.retain(|path| {
        let name = name_from(folder, path).unwrap_or_default();
        let (folders, name) = name.rsplit_once('/').unwrap_or(("", &name));
        let is_memory = |name: &str| {
            let names = ["memory", "memories", "knowledge"];
            names.iter().any(|other| name.eq_ignore_ascii_case(other))
        };
        let is_known = ["MEMORY.md", "USER.md"].contains(&name);
        (is_known || name.ends_with(".md") && folders.split('/').any(is_memory))
            && !is_instructions(path)
            && !is_login(name)
    });
    files.truncate(MOST_MEMORIES);
    remembered(&files)
}

/// Whether a file seems to hold logins, as far as its name says.
fn is_login(name: &str) -> bool {
    const WORDS: [&str; 14] = [
        "apikey",
        "apikeys",
        "credential",
        "credentials",
        "key",
        "keys",
        "login",
        "logins",
        "password",
        "passwords",
        "secret",
        "secrets",
        "token",
        "tokens",
    ];
    let name = name.to_lowercase();
    let mut words = name.split(|letter: char| !letter.is_alphanumeric());
    words.any(|word| WORDS.contains(&word))
}
