//! Many agents take skills from the same folder, `~/.agents/skills`. A small file next to it notes
//! which of the skills come from Mytopus and which agents need them, so that disconnecting one
//! agent takes nothing away from the others.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mytopus_core::names::check_rel_path;
use serde::{Deserialize, Serialize};

use super::files::{self, below, unknown};
use crate::{AgentError, Machine};

const NAME: &str = ".mytopus.json";
const VERSION: u32 = 1;
const ABOUT: &str = "Mytopus notes here which skills in this folder it added, and which agents use \
                     them. Please leave this file as it is.";

/// The folder `~/.agents` with its notes.
pub(crate) struct Shared {
    pub root: PathBuf,
    before: Option<Vec<u8>>,
    notes: Notes,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Notes {
    #[serde(default)]
    about: String,
    #[serde(default)]
    version: u32,
    #[serde(default)]
    skills: BTreeMap<String, Copied>,
    /// Folders that Mytopus made for the skills.
    #[serde(default)]
    folders: BTreeSet<PathBuf>,
}

/// One skill that Mytopus copied into the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Copied {
    pub agents: BTreeSet<String>,
    /// The SHA-256 of each file, by its path inside of the skill.
    pub files: BTreeMap<String, String>,
}

impl Shared {
    pub fn root(machine: &Machine) -> PathBuf {
        machine.home.join(".agents")
    }

    /// Reads the notes. Damaged ones count as missing: every agent also remembers its own copies.
    pub fn open(machine: &Machine) -> Result<Self, AgentError> {
        let root = Self::root(machine);
        let path = root.join(NAME);
        let before = files::read(&path)?;
        let mut notes: Notes = before
            .as_deref()
            .and_then(|data| serde_json::from_slice(data).ok())
            .unwrap_or_default();
        if notes.version > VERSION {
            return Err(unknown(&path, "a newer version of Mytopus wrote it"));
        }
        notes.skills.retain(|name, skill| {
            let safe = |file: &String| check_rel_path(&format!("{name}/{file}")).is_ok();
            !name.contains('/') && skill.files.keys().all(safe)
        });
        Ok(Self {
            root,
            before,
            notes,
        })
    }

    pub fn path(&self) -> PathBuf {
        self.root.join(NAME)
    }

    /// The folder with the skills.
    pub fn skills(&self) -> PathBuf {
        self.root.join("skills")
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.notes.skills.keys()
    }

    pub fn get(&self, name: &str) -> Option<&Copied> {
        self.notes.skills.get(name)
    }

    pub fn set(&mut self, name: &str, skill: Copied) {
        if skill.agents.is_empty() {
            self.notes.skills.remove(name);
        } else {
            self.notes.skills.insert(name.to_owned(), skill);
        }
    }

    /// All files that Mytopus copied here, with their SHA-256.
    pub fn files(&self) -> impl Iterator<Item = (PathBuf, String)> {
        let skills = self.skills();
        self.notes.skills.iter().flat_map(move |(name, skill)| {
            let folder = skills.join(name);
            let files = skill.files.iter();
            files.map(move |(file, hash)| (below(&folder, file), hash.clone()))
        })
    }

    /// All folders that Mytopus made here, also those that nobody needs any more.
    pub fn folders(&self) -> &BTreeSet<PathBuf> {
        &self.notes.folders
    }

    /// Whether one of the skills, or the file with the notes, is in this folder.
    pub fn needs(&self, folder: &Path) -> bool {
        !self.notes.skills.is_empty() && self.path().starts_with(folder)
            || self.files().any(|(file, _)| file.starts_with(folder))
    }

    /// The file with the notes before and after. Without skills it goes away.
    pub fn finish(mut self, folders: BTreeSet<PathBuf>) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        self.notes.about = ABOUT.to_owned();
        self.notes.version = VERSION;
        self.notes.folders = folders;
        let after = (!self.notes.skills.is_empty())
            .then(|| serde_json::to_vec_pretty(&self.notes).ok())
            .flatten();
        (self.before, after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Os;
    use std::fs;

    fn machine(home: &Path) -> Machine {
        Machine {
            os: Os::Linux,
            home: home.to_owned(),
            vars: BTreeMap::new(),
        }
    }

    fn write(home: &Path, text: &str) {
        fs::create_dir_all(home.join(".agents")).unwrap();
        fs::write(home.join(".agents/.mytopus.json"), text).unwrap();
    }

    #[test]
    fn remembers_skills_and_folders() {
        let home = tempfile::tempdir().unwrap();
        let mut shared = Shared::open(&machine(home.path())).unwrap();
        let skill = Copied {
            agents: BTreeSet::from(["codex".to_owned()]),
            files: BTreeMap::from([("SKILL.md".to_owned(), "00".to_owned())]),
        };
        assert!(!shared.needs(&shared.root));
        shared.set("tea", skill.clone());
        assert!(shared.needs(&shared.root));
        assert!(shared.needs(&shared.skills().join("tea")));
        assert!(!shared.needs(&shared.skills().join("coffee")));
        let folders = BTreeSet::from([shared.skills()]);
        let (before, after) = shared.finish(folders.clone());
        assert_eq!(before, None);
        write(
            home.path(),
            std::str::from_utf8(after.as_ref().unwrap()).unwrap(),
        );

        let mut shared = Shared::open(&machine(home.path())).unwrap();
        assert_eq!(shared.get("tea"), Some(&skill));
        assert_eq!(shared.folders(), &folders);
        shared.set("tea", Copied::default());
        assert_eq!(shared.finish(folders), (after, None));
    }

    #[test]
    fn hostile_and_damaged_notes_do_no_harm() {
        let home = tempfile::tempdir().unwrap();
        for text in ["", "{", "[]", "{\"skills\": 3}", "\u{0}"] {
            write(home.path(), text);
            let shared = Shared::open(&machine(home.path())).unwrap();
            assert_eq!(shared.names().count(), 0);
        }
        write(
            home.path(),
            r#"{"skills": {
                "../x": {"agents": ["a"], "files": {"SKILL.md": "0"}},
                "a/b": {"agents": ["a"], "files": {"SKILL.md": "0"}},
                "x": {"agents": ["a"], "files": {"../../.bashrc": "0"}},
                "y": {"agents": ["a"], "files": {"/etc/x": "0"}},
                "good": {"agents": ["a"], "files": {"SKILL.md": "0"}}
            }}"#,
        );
        let shared = Shared::open(&machine(home.path())).unwrap();
        assert_eq!(shared.names().collect::<Vec<_>>(), ["good"]);

        write(home.path(), "{\"version\": 2}");
        assert!(matches!(
            Shared::open(&machine(home.path())),
            Err(AgentError::Unknown { .. })
        ));
    }
}
