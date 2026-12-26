//! Files that Mytopus copies as a whole: skills, and customizations that only one agent
//! understands. A copy that the person changed is theirs from then on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mytopus_core::guard::clean;
use mytopus_core::names::{check_rel_path, file_key, same_file_name};
use mytopus_core::screen::screen;

use super::draft::{Draft, shown};
use super::edit::decode;
use super::files::{self, below, hash};
use super::folders::{fits, name_from, name_in, skill_folders, skill_name};
use super::shared::Shared;
use super::tools;
use crate::{AgentError, Machine, Skill, Wanted};

/// Larger customizations are left out.
pub(crate) const LARGEST_EXTRA: usize = 1024 * 1024;

type Files = BTreeMap<String, Vec<u8>>;
/// SHA-256 by file name.
type Hashes = BTreeMap<String, String>;

/// Where an agent takes skills from.
pub(crate) struct Skills {
    /// Where ours go.
    pub folder: Folder,
    /// More folders that the agent reads. In its own folder, or in the home folder if they start
    /// with `~/`.
    pub also: &'static [&'static str],
    /// The agent finds skills at any depth, not only directly in these folders.
    pub deep: bool,
    /// A list of skills that came with the agent, inside of its folder: one `name:...` per line.
    pub built_in: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Folder {
    /// In the agent's own folder.
    Own(&'static str),
    /// `~/.agents/skills`, which many agents read.
    Shared,
}

impl Skills {
    /// The folder that our copies go to.
    pub fn folder(&self, machine: &Machine, agent_folder: &Path) -> PathBuf {
        match self.folder {
            Folder::Own(name) => below(agent_folder, name),
            Folder::Shared => Shared::root(machine).join("skills"),
        }
    }

    /// The other folders that the agent reads.
    pub fn others(&self, machine: &Machine, agent_folder: &Path) -> Vec<PathBuf> {
        let path = |name: &&str| match name.strip_prefix("~/") {
            Some(name) => below(&machine.home, name),
            None => below(agent_folder, name),
        };
        self.also.iter().map(path).collect()
    }
}

/// Copies what is wanted, brings older copies up to date, and removes those not wanted any more.
pub(crate) fn plan(draft: &mut Draft, wanted: Option<&Wanted>) -> Result<(), AgentError> {
    plan_skills(draft, wanted.map_or(&[], |wanted| &wanted.skills))?;
    let nothing = Files::new();
    plan_extras(draft, wanted.map_or(&nothing, |wanted| &wanted.files))
}

/// Files that belong together: a skill, or a single customization.
struct Group<'a> {
    /// For the person, such as `the skill "tea"`.
    title: String,
    /// The names of the files start here.
    base: PathBuf,
    wanted: Option<&'a Files>,
    /// What we wrote the last time.
    written: Hashes,
}

enum Outcome {
    /// These files are ours.
    Ours(Hashes),
    /// Nothing there is ours (any more).
    Nothing,
    /// The person changed our copy, so it stays as it is.
    Changed,
    /// The person already has something else there.
    Taken,
    /// The way there is a link to another place.
    Link,
}

fn settle(draft: &mut Draft, group: &Group) -> Result<Outcome, AgentError> {
    let nothing = Files::new();
    let wanted = group.wanted.unwrap_or(&nothing);
    let mut now: BTreeMap<&str, Option<Vec<u8>>> = BTreeMap::new();
    for name in wanted.keys().chain(group.written.keys()) {
        let data = match draft.read(&below(&group.base, name)) {
            Ok(data) => data,
            Err(AgentError::Link(_)) => return Ok(Outcome::Link),
            // Something that is not a file, or a huge one. It can't be ours.
            Err(AgentError::Unknown { .. }) if group.written.is_empty() => {
                return Ok(Outcome::Taken);
            }
            Err(AgentError::Unknown { .. }) => return Ok(Outcome::Changed),
            Err(error) => return Err(error),
        };
        now.insert(name, data);
    }
    let on_disk = |name: &str| now.get(name).and_then(Option::as_ref);
    let is_changed =
        |(name, old): (&String, &String)| on_disk(name).is_some_and(|data| hash(data) != *old);
    let is_there = |(name, data): (&String, &Vec<u8>)| on_disk(name) == Some(data);
    let is_free = |(name, data): (&String, &Vec<u8>)| {
        group.written.contains_key(name) || on_disk(name).is_none_or(|now| now == data)
    };
    let missing = group.written.keys().filter(|name| on_disk(name).is_none());
    let missing = missing.count();

    if group.wanted.is_none() {
        if group.written.iter().any(is_changed) {
            return Ok(Outcome::Changed);
        }
    } else if group.written.is_empty() {
        let is_same = |(name, data): (&String, &Vec<u8>)| {
            on_disk(name).is_some_and(|now| says_the_same(now, data))
        };
        if wanted.iter().all(is_same) {
            // The person has the same already.
            return Ok(Outcome::Nothing);
        }
        if wanted.keys().any(|name| on_disk(name).is_some()) {
            return Ok(Outcome::Taken);
        }
    } else if !wanted.iter().all(is_there)
        && (group.written.iter().any(is_changed)
            || !wanted.iter().all(is_free)
            || missing > 0 && missing < group.written.len())
    {
        return Ok(Outcome::Changed);
    }

    let agent = draft.agent.name;
    let title = &group.title;
    let why = match (group.wanted.is_some(), group.written.is_empty()) {
        (true, true) => format!("Copies {title} to {agent}"),
        (true, false) => format!("Updates {title} in {agent}"),
        (false, _) => format!("Removes {title} from {agent}"),
    };
    for (name, before) in now {
        let after = wanted.get(name).cloned();
        let ours = |old: &String| before.as_ref().is_some_and(|data| hash(data) == *old);
        if after.is_some() || group.written.get(name).is_some_and(ours) {
            draft.change_own(&below(&group.base, name), before, after, why.clone());
        }
    }
    if group.wanted.is_none() {
        return Ok(Outcome::Nothing);
    }
    let hashes = wanted.iter().map(|(name, data)| (name.clone(), hash(data)));
    Ok(Outcome::Ours(hashes.collect()))
}

/// Whether two files say the same. The brain keeps texts in one form, but a file of the person can
/// have the line ends of Windows, a mark at its start, empty lines at its end, or invisible
/// characters that came along when somebody copied a text. If they seem to be hidden on purpose,
/// the files are different, because the agent reads them.
fn says_the_same(one: &[u8], other: &[u8]) -> bool {
    if one == other {
        return true;
    }
    let (Ok((_, one)), Ok((_, other))) = (decode(one), decode(other)) else {
        return false;
    };
    let is_open = |text: &str| !screen(text).hidden;
    one.trim_end().lines().eq(other.trim_end().lines())
        || clean(one).trim_end() == clean(other).trim_end() && is_open(one) && is_open(other)
}

/// Keeps the record of a group, and tells the person if it was left alone.
fn remember(draft: &mut Draft, group: &Group, outcome: &Outcome) {
    let agent = draft.agent.name;
    let title = &group.title;
    let is_wanted = group.wanted.is_some();
    match outcome {
        Outcome::Changed if is_wanted => {
            draft.note(format!(
                "You changed {title} in {agent}, so Mytopus leaves it as it is."
            ));
            return;
        }
        Outcome::Changed => draft.note(format!("You changed {title} in {agent}, so it stays.")),
        Outcome::Taken => draft.note(format!(
            "There is already something different in the place of {title} in {agent}. It stays as \
             it is."
        )),
        Outcome::Link => draft.note(format!(
            "The folder for {title} is a link to another place, so Mytopus did not change it."
        )),
        Outcome::Ours(_) | Outcome::Nothing => {}
    }
    let files = &mut draft.record.files;
    for name in group.written.keys() {
        files.remove(&below(&group.base, name));
    }
    if let Outcome::Ours(hashes) = outcome {
        for (name, hash) in hashes {
            files.insert(below(&group.base, name), hash.clone());
        }
    }
}

/// The files from the last record in a folder, by their names from there on.
fn recorded(draft: &Draft, folder: &Path) -> Hashes {
    let inside = draft.last.files.iter().filter_map(|(path, hash)| {
        let name = name_from(folder, path)?;
        check_rel_path(&name).ok()?;
        Some((name, hash.clone()))
    });
    inside.collect()
}

fn plan_skills(draft: &mut Draft, wanted: &[Skill]) -> Result<(), AgentError> {
    let agent = draft.agent;
    let Some(table) = &agent.skills else {
        return Ok(());
    };
    let folder = table.folder(draft.machine, &draft.folder);
    if table.folder == Folder::Shared {
        let shared = Shared::open(draft.machine)?;
        draft.allow(&shared.root);
        draft.shared = Some(shared);
    }
    // What this agent got from us, by the name of the skill.
    let mut written: BTreeMap<String, Hashes> = BTreeMap::new();
    for (name, hash) in recorded(draft, &folder) {
        if let Some((skill, file)) = name.split_once('/') {
            let files = written.entry(skill.to_owned()).or_default();
            files.insert(file.to_owned(), hash);
        }
    }
    if draft.leads_out(&folder.join(tools::OWN)) {
        if !wanted.is_empty() || !written.is_empty() {
            draft.note(format!(
                "The skill folder {} is a link to another place. Mytopus does not write through \
                 links, so it did not change any skills there.",
                folder.display()
            ));
        }
        return Ok(());
    }
    let goals = goals(draft, table, &folder, wanted, &written);
    let mut names: BTreeSet<String> = written.keys().cloned().collect();
    names.extend(goals.keys().map(|&name| name.to_owned()));
    if let Some(shared) = &draft.shared {
        let uses = |name: &&String| {
            let skill = shared.get(name);
            skill.is_some_and(|skill| skill.agents.contains(agent.id))
        };
        names.extend(shared.names().filter(uses).cloned());
    }
    for name in names {
        let copied = draft.shared.as_ref().and_then(|shared| shared.get(&name));
        let mut copied = copied.cloned().unwrap_or_default();
        let mut group = Group {
            title: format!("the skill {}", shown(&name)),
            base: folder.join(&name),
            wanted: goals.get(name.as_str()).map(|skill| &skill.files),
            written: written.remove(&name).unwrap_or_default(),
        };
        copied.agents.remove(agent.id);
        if group.wanted.is_none() && !copied.agents.is_empty() {
            // Another agent still needs it.
            remember(draft, &group, &Outcome::Nothing);
            if let Some(shared) = &mut draft.shared {
                shared.set(&name, copied);
            }
            continue;
        }
        if !copied.files.is_empty() {
            // Another agent may have changed the copy since, so the notes in the shared folder are
            // newer than what this agent remembers.
            let files = &mut draft.record.files;
            for file in group.written.keys() {
                files.remove(&below(&group.base, file));
            }
            group.written = std::mem::take(&mut copied.files);
            for (file, hash) in &group.written {
                files.insert(below(&group.base, file), hash.clone());
            }
        }
        let outcome = settle(draft, &group)?;
        remember(draft, &group, &outcome);
        if let Some(shared) = &mut draft.shared {
            match outcome {
                Outcome::Ours(files) => copied.files = files,
                Outcome::Changed if group.wanted.is_some() => copied.files = group.written,
                _ => copied.agents.clear(),
            }
            if !copied.files.is_empty() {
                copied.agents.insert(agent.id.to_owned());
            }
            shared.set(&name, copied);
        }
    }
    Ok(())
}

/// The skills that should be there, by name. Tells the person about those that can't be.
fn goals<'a>(
    draft: &mut Draft,
    table: &Skills,
    folder: &Path,
    wanted: &'a [Skill],
    written: &BTreeMap<String, Hashes>,
) -> BTreeMap<&'a str, &'a Skill> {
    let agent = draft.agent.name;
    // All skills the agent has from elsewhere. Two with the same name would show up twice.
    let mut others = Vec::new();
    if !wanted.is_empty() {
        for other in table.others(draft.machine, &draft.folder) {
            others.extend(skill_folders(&other, table.deep, true));
        }
        others.retain(|other| !other.starts_with(folder));
        let ours = |path: &PathBuf| {
            let name = path.file_name().and_then(|name| name.to_str());
            let in_notes = |name| draft.shared.as_ref().is_some_and(|s| s.get(name).is_some());
            name.is_some_and(|name| written.contains_key(name) || in_notes(name))
        };
        let beside = skill_folders(folder, false, true);
        others.extend(beside.into_iter().filter(|path| !ours(path)));
    }
    let others: Vec<(Option<String>, PathBuf)> = others
        .into_iter()
        .map(|path| (skill_name(&path), path))
        .collect();

    let mut goals: BTreeMap<&str, &Skill> = BTreeMap::new();
    for skill in wanted {
        let title = format!("The skill {}", shown(&skill.name));
        if let Err(why) = check_skill(skill) {
            draft.note(format!("{title} was left out: {why}."));
            continue;
        }
        if goals.keys().any(|name| same_file_name(name, &skill.name)) {
            draft.note(format!(
                "{title} was left out: there are two with this name."
            ));
            continue;
        }
        let own_name = skill.files.get("SKILL.md").and_then(|data| name_in(data));
        let twin = others.iter().find(|(name, path)| {
            // In the same place it is not a twin but the thing itself. `settle` looks at that.
            let same_place = *path == folder.join(&skill.name);
            let folder_name = path.file_name().and_then(|name| name.to_str());
            !same_place
                && (folder_name.is_some_and(|name| same_file_name(name, &skill.name))
                    || name.is_some() && *name == own_name)
        });
        if let Some((_, path)) = twin {
            let is_same = |(name, data): (&String, &Vec<u8>)| {
                let there = files::read(&below(path, name)).ok().flatten();
                there.is_some_and(|there| says_the_same(&there, data))
            };
            if !skill.files.iter().all(is_same) {
                draft.note(format!(
                    "There is already a skill {} for {agent} in {}. Mytopus did not add a second \
                     one.",
                    shown(&skill.name),
                    path.display()
                ));
            }
            continue;
        }
        goals.insert(&skill.name, skill);
    }
    goals
}

fn check_skill(skill: &Skill) -> Result<(), String> {
    if skill.name.contains(['/', '.']) {
        return Err("its name has a dot or a slash in it".into());
    }
    if !skill.files.contains_key("SKILL.md") {
        return Err("the file SKILL.md is missing".into());
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for name in skill.files.keys() {
        check_rel_path(&format!("{}/{name}", skill.name)).map_err(|why| why.to_string())?;
        if !seen.insert(file_key(name)) {
            return Err("two of its files have the same name".into());
        }
    }
    let is_in_a_file = |name: &String| {
        let mut folders = name.match_indices('/').map(|(end, _)| &name[..end]);
        folders.any(|folder| seen.contains(folder))
    };
    if seen.iter().any(is_in_a_file) {
        return Err("a file and a folder in it have the same name".into());
    }
    Ok(())
}

fn plan_extras(draft: &mut Draft, wanted: &Files) -> Result<(), AgentError> {
    let agent = draft.agent;
    if !wanted.is_empty() && agent.movable().next().is_none() {
        draft.note(format!(
            "Mytopus can't add files such as key bindings or commands to {}, so it left them out.",
            agent.name
        ));
    }
    let fits_table = |name: &str| agent.movable().any(|pattern| fits(pattern, name));
    let mut goals: BTreeMap<&str, Files> = BTreeMap::new();
    for (name, data) in wanted.iter().filter(|_| agent.movable().next().is_some()) {
        let problem = if let Err(why) = check_rel_path(name) {
            why.to_string()
        } else if !fits_table(name) {
            format!("Mytopus does not write this file for {}", agent.name)
        } else if data.len() > LARGEST_EXTRA {
            "it is too large".to_owned()
        } else if goals.keys().any(|other| same_file_name(other, name)) {
            "there are two with this name".to_owned()
        } else {
            goals.insert(name, Files::from([(name.clone(), data.clone())]));
            continue;
        };
        draft.note(format!("The file {} was left out: {problem}.", shown(name)));
    }
    let mut written = recorded(draft, &draft.folder);
    written.retain(|name, _| fits_table(name));
    let mut names: BTreeSet<&str> = written.keys().map(String::as_str).collect();
    names.extend(goals.keys());
    for name in names {
        let old = written.get(name);
        let group = Group {
            title: format!("the file {}", shown(name)),
            base: draft.folder.clone(),
            wanted: goals.get(name),
            written: old
                .map(|old| (name.to_owned(), old.clone()))
                .into_iter()
                .collect(),
        };
        let outcome = settle(draft, &group)?;
        remember(draft, &group, &outcome);
    }
    Ok(())
}
