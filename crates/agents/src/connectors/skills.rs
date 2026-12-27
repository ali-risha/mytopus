//! Where an agent has skills, and whose they are: the person's own, those of their account, and
//! those of plugins.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use super::files::below;
use super::find::text;
use super::folders::{
    folders_like, has_skill, is_folder, is_real, name_from, skill_folders, skill_name,
};
use super::shared::Shared;
use crate::{Machine, Skill, Source};

/// Where an agent takes skills from.
pub(crate) struct Skills {
    /// Where ours go.
    pub folder: Folder,
    /// More folders that the agent reads. In its own folder, or in the home folder if they start
    /// with `~/`.
    pub also: &'static [&'static str],
    /// A list of skills that came with the agent, inside of its folder: one `name:...` per line.
    pub list_of_built_in: Option<&'static str>,
    /// Folders with skills from elsewhere, as patterns such as `plugins/*`, and whose they are.
    /// They start in the same places as those in `also`.
    pub added: &'static [(&'static str, Whose)],
    /// Finds the skills that no pattern can tell. Gets the agent's folder.
    pub more: fn(&Machine, &Path) -> Vec<Place>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Folder {
    /// In the agent's own folder.
    Own(&'static str),
    /// `~/.agents/skills`, which many agents read.
    Shared,
}

/// Who a folder with skills belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whose {
    Person,
    Account,
    /// The plugin that has the name of the folder.
    Plugin,
}

/// The folder of one skill.
pub(crate) type Place = (PathBuf, Source);

impl Skills {
    /// A single folder without anything special, to start from.
    pub const SIMPLE: Self = Self {
        folder: Folder::Own("skills"),
        also: &[],
        list_of_built_in: None,
        added: &[],
        more: |_, _| Vec::new(),
    };

    /// The folder that our copies go to.
    pub fn folder(&self, machine: &Machine, agent_folder: &Path) -> PathBuf {
        match self.folder {
            Folder::Own(name) => below(agent_folder, name),
            Folder::Shared => Shared::root(machine).join("skills"),
        }
    }

    /// The folders that belong to this agent, or to all of them together.
    fn own_folders(&self, machine: &Machine, agent_folder: &Path) -> Vec<PathBuf> {
        let mut folders = vec![self.folder(machine, agent_folder)];
        let own = self.also.iter().filter(|name| !name.starts_with("~/"));
        folders.extend(own.map(|name| below(agent_folder, name)));
        folders
    }

    /// The names of the skills that came with the agent.
    pub fn built_in(&self, agent_folder: &Path) -> BTreeSet<String> {
        let list = self.list_of_built_in.map(|name| below(agent_folder, name));
        let list = list.and_then(|path| text(&path)).unwrap_or_default();
        let names = list.lines().filter_map(|line| line.split_once(':'));
        names.map(|(name, _)| name.trim().to_owned()).collect()
    }

    /// The skills in the folders of other agents that this agent reads as well.
    pub fn of_others(&self, machine: &Machine) -> Vec<PathBuf> {
        let names = self.also.iter().filter_map(|name| name.strip_prefix("~/"));
        names
            .flat_map(|name| skill_folders(&below(&machine.home, name), false, true))
            .collect()
    }

    /// All other skills that the agent has, at any depth. Each one is there once. Linked ones only
    /// count if `links` is set.
    pub fn all(&self, machine: &Machine, agent_folder: &Path, links: bool) -> Vec<Place> {
        let mut added = Vec::new();
        for (pattern, whose) in self.added {
            added.extend(added_skills(machine, agent_folder, pattern, *whose));
        }
        added.extend((self.more)(machine, agent_folder));
        let is_added: BTreeSet<PathBuf> = added.iter().map(|(path, _)| path.clone()).collect();

        let own = self.own_folders(machine, agent_folder).into_iter();
        let own = own.flat_map(|folder| skill_folders(&folder, true, links));
        let own = own.filter(|path| !is_added.contains(path));
        let mut all: Vec<Place> = own.map(|path| (path, Source::Own)).collect();
        all.append(&mut added);
        let mut seen = BTreeSet::new();
        all.retain(|(path, _)| seen.insert(path.clone()));
        all
    }
}

/// Whether the skill in a folder has one of these names.
pub(crate) fn is_one_of(path: &Path, names: &BTreeSet<String>) -> bool {
    if names.is_empty() {
        return false;
    }
    let folder_name = || Some(path.file_name()?.to_str()?.to_owned());
    let name = skill_name(path).or_else(folder_name);
    name.is_some_and(|name| names.contains(&name))
}

fn added_skills(machine: &Machine, folder: &Path, pattern: &str, whose: Whose) -> Vec<Place> {
    // The settings folder of an agent may be a link, but nothing in it.
    let in_home = pattern.strip_prefix("~/");
    let (start, pattern) = match in_home.and_then(|name| name.split_once('/')) {
        Some((first, rest)) => (machine.home.join(first), rest),
        None => (folder.to_owned(), pattern),
    };
    let mut skills = Vec::new();
    for place in folders_like(&start, pattern) {
        let from = match whose {
            Whose::Person => Source::Own,
            Whose::Account => Source::Account,
            Whose::Plugin => {
                let name = place.file_name().unwrap_or_default().to_string_lossy();
                Source::Plugin(name.into_owned())
            }
        };
        // A plugin can be nothing but one skill.
        if whose == Whose::Plugin && has_skill(&place, false) {
            skills.push((place.clone(), from.clone()));
        }
        let inside = skill_folders(&place, true, false).into_iter();
        skills.extend(inside.map(|path| (path, from.clone())));
    }
    skills
}

/// The skills of installed plugins in a folder like the one of Claude Code. `cache` in it has a
/// folder for each version of a plugin, also for old ones, so only one of them counts: the one
/// that `installed_plugins.json` names, or else the newest.
pub(crate) fn of_installed_plugins(folder: &Path) -> Vec<Place> {
    let list = text(&folder.join("installed_plugins.json"));
    let list: Option<Value> = list.and_then(|text| serde_json::from_str(&text).ok());
    let mut paths = Vec::new();
    if let Some(list) = &list {
        let is_empty = |plugins: &Value| match plugins {
            Value::Object(plugins) => plugins.is_empty(),
            Value::Array(plugins) => plugins.is_empty(),
            _ => false,
        };
        if list.get("plugins").is_some_and(is_empty) {
            return Vec::new();
        }
        install_paths(list, &mut paths);
    }
    let mut installed: Vec<PathBuf> = paths
        .iter()
        .filter_map(|path| safe_path(Path::new(path), folder))
        .collect();
    if installed.is_empty() {
        // The list is missing, in another format, or from another computer.
        installed = folders_like(folder, "cache/*/*/*");
    }

    // By the folder with all versions of the plugin.
    let mut plugins: BTreeMap<PathBuf, (String, Vec<PathBuf>)> = BTreeMap::new();
    for path in installed {
        let Some(name) = name_from(folder, &path) else {
            continue;
        };
        let names: Vec<&str> = name.split('/').collect();
        let (key, plugin) = match (names.as_slice(), path.parent()) {
            (["cache", _, plugin, _], Some(versions)) => (versions.to_owned(), *plugin),
            ([.., plugin], _) => (path.clone(), *plugin),
            _ => continue,
        };
        let entry = plugins.entry(key).or_default();
        entry.0 = plugin.to_owned();
        entry.1.push(path);
    }
    let mut skills = Vec::new();
    for (plugin, versions) in plugins.into_values() {
        let Some(version) = newest(versions) else {
            continue;
        };
        let inside = skill_folders(&version.join("skills"), true, false).into_iter();
        skills.extend(inside.map(|path| (path, Source::Plugin(plugin.clone()))));
    }
    skills
}

/// All texts under the key `installPath`, wherever they stand.
fn install_paths<'a>(value: &'a Value, paths: &mut Vec<&'a str>) {
    match value {
        Value::Object(entries) => {
            for (key, value) in entries {
                match value {
                    Value::String(path) if key == "installPath" => paths.push(path),
                    _ => install_paths(value, paths),
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|value| install_paths(value, paths)),
        _ => {}
    }
}

/// The path of a plugin from the list, if it really is a folder in the folder with the plugins.
fn safe_path(path: &Path, folder: &Path) -> Option<PathBuf> {
    let leads_out = |part| matches!(part, Component::ParentDir | Component::CurDir);
    if path.components().any(leads_out) {
        return None;
    }
    let name = path.strip_prefix(folder).ok()?;
    // Less than that is a folder with many plugins, also ones that are not installed.
    if name.components().count() < 2 {
        return None;
    }
    let path = folder.join(name);
    (is_real(&path, folder) && is_folder(&path)).then_some(path)
}

/// The newest version, by its number. If one of them has none, the one that came last.
fn newest(versions: Vec<PathBuf>) -> Option<PathBuf> {
    let number = |path: &PathBuf| version_number(path.file_name()?.to_str()?);
    if versions.iter().all(|path| number(path).is_some()) {
        return versions.into_iter().max_by_key(number);
    }
    let time = |path: &PathBuf| {
        let changed = fs::symlink_metadata(path).and_then(|found| found.modified());
        changed.unwrap_or(SystemTime::UNIX_EPOCH)
    };
    versions
        .into_iter()
        .max_by_key(|path| (time(path), Reverse(path.clone())))
}

/// `1.10.0` as numbers, and whether it is a finished version and not one such as `1.10.0-beta`.
fn version_number(name: &str) -> Option<(Vec<u64>, bool)> {
    let name = name.strip_prefix('v').unwrap_or(name);
    let name = name.split('+').next().unwrap_or(name);
    let (numbers, is_finished) = match name.split_once('-') {
        Some((numbers, _)) => (numbers, false),
        None => (name, true),
    };
    let numbers: Result<Vec<u64>, _> = numbers.split('.').map(str::parse).collect();
    Some((numbers.ok()?, is_finished))
}

/// Whether a skill of a plugin only works together with other files of that plugin: it names the
/// folder of the plugin, or a file outside of its own folder.
pub fn needs_its_plugin(skill: &Skill) -> bool {
    skill.files.iter().any(|(name, data)| {
        let depth = name.matches('/').count();
        std::str::from_utf8(data)
            .is_ok_and(|text| text.contains("CLAUDE_PLUGIN_ROOT") || leads_out(text, depth))
    })
}

/// Whether a text names a path that goes up by more folders than there are. `depth` is the number
/// of folders that the file with this text is in.
fn leads_out(text: &str, depth: usize) -> bool {
    let is_end = |letter: char| {
        letter.is_whitespace() || "\"'`()[]{}<>$=,;:|&*!?@#".contains(letter) || letter.is_control()
    };
    let mut words = text
        .split(is_end)
        .filter(|word| word.contains("../") || word.contains("..\\"));
    words.any(|word| {
        let mut level = Some(depth);
        for part in word.split(['/', '\\']) {
            level = match (part, level) {
                ("" | ".", level) => level,
                ("..", Some(level)) => level.checked_sub(1),
                (_, level) => level.map(|level| level + 1),
            };
            if level.is_none() {
                return true;
            }
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        let newest = |names: &[&str]| {
            let paths = names.iter().map(PathBuf::from).collect();
            let path = newest(paths).unwrap();
            path.to_str().unwrap().to_owned()
        };
        assert_eq!(newest(&["1.9.0", "1.10.0", "1.2.30"]), "1.10.0");
        assert_eq!(newest(&["v2.0.0", "1.10.0"]), "v2.0.0");
        assert_eq!(newest(&["2.0.0-beta.1", "2.0.0", "1.0.0+x"]), "2.0.0");
        assert!(super::newest(Vec::new()).is_none());
        for name in [
            "",
            "main",
            "1.x",
            "a1b2c3",
            "1..2",
            "99999999999999999999999",
        ] {
            assert_eq!(version_number(name), None, "{name}");
        }
    }

    #[test]
    fn sees_what_needs_the_rest_of_a_plugin() {
        for (file, text, needs) in [
            ("SKILL.md", "Make tea.", false),
            ("SKILL.md", "Run ${CLAUDE_PLUGIN_ROOT}/x.sh", true),
            ("run.sh", "cd \"$CLAUDE_PLUGIN_ROOT\"", true),
            ("SKILL.md", "Read [this](../tea/SKILL.md).", true),
            ("SKILL.md", "Run `..\\tools\\x.cmd`.", true),
            ("SKILL.md", "Read scripts/../cups.md, then ./cups.md", false),
            ("SKILL.md", "Read scripts/../../cups.md", true),
            ("SKILL.md", "Run ${CLAUDE_SKILL_DIR}/../x.sh", true),
            ("SKILL.md", "Wait ... or 1..2 or .../x", false),
            ("SKILL.md", "@../cups.md", true),
            ("scripts/x.py", "open('../cups.md')", false),
            ("scripts/x.py", "open('../../cups.md')", true),
            ("scripts/deep/x.py", "open('../../cups.md')", false),
        ] {
            let skill = Skill {
                name: "tea".into(),
                files: BTreeMap::from([(file.to_owned(), text.as_bytes().to_vec())]),
            };
            assert_eq!(needs_its_plugin(&skill), needs, "{file}: {text}");
        }
        let skill = Skill {
            name: "tea".into(),
            files: BTreeMap::from([("cup.png".to_owned(), b"\xff../../x".to_vec())]),
        };
        assert!(!needs_its_plugin(&skill));
    }
}
