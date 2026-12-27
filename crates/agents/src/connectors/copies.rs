//! Files that Mytopus copies as a whole: skills, and customizations that only one agent
//! understands. A copy that the person changed is theirs from then on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mytopus_core::guard::clean;
use mytopus_core::names::{check_rel_path, file_key, same_file_name};
use mytopus_core::screen::screen;

use super::commands::{self, as_skill, command_name};
use super::draft::{Draft, shown};
use super::edit::decode;
use super::files::{self, below, hash};
use super::folders::{fits, name_from, name_in, skill_name};
use super::shared::Shared;
use super::skills::{Folder, Skills, is_one_of};
use super::tools;
use crate::{AgentError, Skill, Source, Wanted};

/// Larger customizations are left out.
pub(crate) const LARGEST_EXTRA: usize = 1024 * 1024;

type Files = BTreeMap<String, Vec<u8>>;
/// SHA-256 by file name.
type Hashes = BTreeMap<String, String>;

/// Copies what is wanted, brings older copies up to date, and removes those not wanted any more.
pub(crate) fn plan(draft: &mut Draft, wanted: Option<&Wanted>) -> Result<(), AgentError> {
    let nothing = Wanted::default();
    let wanted = wanted.unwrap_or(&nothing);
    plan_skills(draft, wanted)?;
    plan_extras(draft, wanted)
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

/// Something that belongs to the person and that the brain knows, too.
struct Original<'a> {
    /// For the person, such as `your skill "tea"`.
    title: String,
    /// The names of the files start here.
    base: &'a Path,
    wanted: &'a Files,
    /// The content that the brain has as an earlier version.
    settled: Hashes,
    /// Folders of other skills. What is in them belongs to those.
    others: &'a [PathBuf],
}

/// Brings an original up to date, if nothing gets lost by that: every file that changes or goes away
/// must be one that the brain has as an earlier version. Otherwise nothing changes at all. The
/// original still belongs to the person, so it is in no record, and it stays after disconnecting.
///
/// Returns whether it was an earlier version, so that it is up to date now.
fn update_original(draft: &mut Draft, original: &Original) -> Result<bool, AgentError> {
    let Original {
        base,
        wanted,
        settled,
        ..
    } = original;
    let shared = Shared::root(draft.machine);
    let Some(place) = [&draft.folder, &shared]
        .into_iter()
        .find(|place| base.starts_with(place))
    else {
        return Ok(false);
    };
    let mut changes = Vec::new();
    let mut is_known = false;
    let names: BTreeSet<&String> = wanted.keys().chain(settled.keys()).collect();
    for name in names {
        let path = below(base, name);
        if has_link(&path, place) {
            return Ok(false);
        }
        let now = match draft.read(&path) {
            Ok(now) => now,
            Err(AgentError::Link(_) | AgentError::Unknown { .. }) => return Ok(false),
            Err(error) => return Err(error),
        };
        let new = wanted.get(name);
        let old = settled.get(name);
        let is_settled = now.as_ref().is_some_and(|now| old == Some(&hash(now)));
        is_known |= is_settled;
        match (&now, new) {
            (Some(now), Some(new)) if says_the_same(now, new) => continue,
            (Some(_), _) if !is_settled => return Ok(false),
            // The person deleted it, and the brain does not know that yet.
            (None, Some(_)) if old.is_some() => return Ok(false),
            // Windows and Mac see one file here.
            (Some(_), None) if wanted.keys().any(|other| same_file_name(other, name)) => {
                return Ok(false);
            }
            (None, None) => continue,
            _ => {}
        }
        let is_in = |folder: &PathBuf| folder != base && path.starts_with(folder);
        if original.others.iter().any(is_in) {
            return Ok(false);
        }
        changes.push((path, now, new.cloned()));
    }
    if is_known {
        let why = format!("Updates {} in {}", original.title, draft.agent.name);
        for (path, before, after) in changes {
            draft.change(&path, before, after, why.clone());
        }
    }
    Ok(is_known)
}

/// Whether there is a link on the way to a file, wherever it leads. The file may be missing.
pub(crate) fn has_link(path: &Path, place: &Path) -> bool {
    let mut parts = path.ancestors().take_while(|part| *part != place);
    parts.any(|part| files::look(part).is_ok_and(|there| there.is_some_and(|it| it.is_symlink())))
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

/// The files from a list that are in a folder, by their names from there on.
fn within(files: &BTreeMap<PathBuf, String>, folder: &Path) -> Hashes {
    let inside = files.iter().filter_map(|(path, hash)| {
        let name = name_from(folder, path)?;
        check_rel_path(&name).ok()?;
        Some((name, hash.clone()))
    });
    inside.collect()
}

fn plan_skills(draft: &mut Draft, wanted: &Wanted) -> Result<(), AgentError> {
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
    for (name, hash) in within(&draft.last.files, &folder) {
        if let Some((skill, file)) = name.split_once('/') {
            let files = written.entry(skill.to_owned()).or_default();
            files.insert(file.to_owned(), hash);
        }
    }
    if draft.leads_out(&folder.join(tools::OWN)) {
        if !wanted.skills.is_empty() || !written.is_empty() {
            draft.note(format!(
                "The skill folder {} is a link to another place. Mytopus does not write through \
                 links, so it did not change any skills there.",
                folder.display()
            ));
        }
        return Ok(());
    }
    let goals = if wanted.skills.is_empty() {
        BTreeMap::new()
    } else {
        let twins = twins(draft, table, &folder, &wanted.files, &written);
        goals(draft, &twins, &folder, wanted)?
    };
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

/// Something that the agent has from elsewhere. A skill with the same name would show up twice.
struct Twin {
    path: PathBuf,
    /// The name of its folder.
    folder_name: Option<String>,
    /// The name that it gives itself.
    own_name: Option<String>,
    /// A command as a skill.
    command: Option<Skill>,
    /// Whether the person or the agent made it, in a folder of this agent or in the shared one.
    is_own: bool,
}

struct Twins {
    all: Vec<Twin>,
    /// The folders of all skills, also of ours.
    places: Vec<PathBuf>,
}

impl Twin {
    fn has_name(&self, name: &str) -> bool {
        let folder_name = self.folder_name.as_ref();
        folder_name.is_some_and(|folder_name| same_file_name(folder_name, name))
    }

    fn calls_itself(&self, name: Option<&String>) -> bool {
        name.is_some() && self.own_name.as_ref() == name
    }

    /// Which of the skills it is. Two can fit: one by the name of the folder, and one by the name in
    /// `SKILL.md`. Only one of them may ever change it, or else they would take turns.
    fn is_version_of<'a>(&self, skills: &'a [Skill]) -> Option<&'a Skill> {
        let mut by_folder = skills.iter();
        let by_folder = by_folder.find(|skill| self.has_name(&skill.name));
        let own_name = |skill: &&Skill| self.calls_itself(own_name(skill).as_ref());
        by_folder.or_else(|| skills.iter().find(own_name))
    }

    /// Whether all files are there and say the same.
    fn has_all(&self, files: &Files) -> bool {
        files.iter().all(|(name, data)| {
            let there = match &self.command {
                Some(command) => command.files.get(name).cloned(),
                None => files::read(&below(&self.path, name)).ok().flatten(),
            };
            there.is_some_and(|there| says_the_same(&there, data))
        })
    }
}

/// The name that a skill gives itself.
fn own_name(skill: &Skill) -> Option<String> {
    skill.files.get("SKILL.md").and_then(|data| name_in(data))
}

/// All skills and commands that the agent has from elsewhere: from the person, the account, plugins
/// and other agents. `files` are the customizations that the agent gets. Some of them are commands.
fn twins(
    draft: &Draft,
    table: &Skills,
    folder: &Path,
    files: &Files,
    written: &BTreeMap<String, Hashes>,
) -> Twins {
    let built_in = table.built_in(&draft.folder);
    let of_others = table.of_others(draft.machine).into_iter();
    let mut paths: Vec<(PathBuf, bool)> = of_others.map(|path| (path, false)).collect();
    for (path, from) in table.all(draft.machine, &draft.folder, true) {
        let is_own = from == Source::Own && !is_one_of(&path, &built_in);
        paths.push((path, is_own));
    }
    let places = paths.iter().map(|(path, _)| path.clone()).collect();
    // A skill of ours can have others in it.
    let is_ours = |path: &PathBuf| {
        let name = name_from(folder, path).unwrap_or_default();
        let name = name.split('/').next().unwrap_or_default();
        let in_notes = |shared: &Shared| shared.get(name).is_some();
        written.contains_key(name) || draft.shared.as_ref().is_some_and(in_notes)
    };
    paths.retain(|(path, _)| !is_ours(path));
    let skills = paths.into_iter().map(|(path, is_own)| Twin {
        folder_name: path.file_name().and_then(|n| n.to_str()).map(Into::into),
        own_name: skill_name(&path),
        command: None,
        path,
        is_own,
    });

    let patterns = draft.agent.commands;
    let mut commands: Vec<(PathBuf, Skill)> = Vec::new();
    for (path, name) in commands::commands(&draft.folder, patterns) {
        let data = files::read(&path).ok().flatten().unwrap_or_default();
        // Ours goes away again if it is not wanted any more.
        let is_ours = draft.last.files.get(&path) == Some(&hash(&data));
        if let Some(skill) = as_skill(&name, &data).filter(|_| !is_ours) {
            commands.push((path, skill));
        }
    }
    for (name, data) in files {
        let skill = command_name(patterns, name).and_then(|name| as_skill(name, data));
        if let Some(skill) = skill.filter(|_| check_rel_path(name).is_ok()) {
            commands.push((below(&draft.folder, name), skill));
        }
    }
    let commands = commands.into_iter().map(|(path, skill)| Twin {
        path,
        folder_name: Some(skill.name.clone()),
        own_name: Some(skill.name.clone()),
        command: Some(skill),
        is_own: false,
    });
    Twins {
        all: skills.chain(commands).collect(),
        places,
    }
}

/// The skills that should be there, by name. Tells the person about those that can't be. Those that
/// the person has already are not among them, but they are brought up to date.
fn goals<'a>(
    draft: &mut Draft,
    twins: &Twins,
    folder: &Path,
    wanted: &'a Wanted,
) -> Result<BTreeMap<&'a str, &'a Skill>, AgentError> {
    let agent = draft.agent.name;
    let mut goals: BTreeMap<&str, &Skill> = BTreeMap::new();
    for skill in &wanted.skills {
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
        let own_name = own_name(skill);
        let is_twin =
            |twin: &&Twin| twin.has_name(&skill.name) || twin.calls_itself(own_name.as_ref());
        let same: Vec<&Twin> = twins.all.iter().filter(is_twin).collect();
        let mut is_there = false;
        for twin in &same {
            let is_original = twin.is_own
                && twin
                    .is_version_of(&wanted.skills)
                    .is_some_and(|other| other.name == skill.name);
            let original = Original {
                title: format!("your skill {}", shown(&skill.name)),
                base: &twin.path,
                wanted: &skill.files,
                settled: within(&wanted.settled, &twin.path),
                others: &twins.places,
            };
            is_there |= is_original && update_original(draft, &original)?;
            is_there |= twin.has_all(&skill.files);
        }
        if is_there {
            continue;
        }
        // In the same place it is not a twin but the thing itself. `settle` looks at that.
        let same_place = folder.join(&skill.name);
        if let Some(twin) = same.first()
            && same.iter().all(|twin| twin.path != same_place)
        {
            let kind = match twin.command {
                Some(_) => "command",
                None => "skill",
            };
            draft.note(format!(
                "There is already a {kind} {} for {agent} in {}. Mytopus did not add a second one.",
                shown(&skill.name),
                twin.path.display()
            ));
            continue;
        }
        goals.insert(&skill.name, skill);
    }
    Ok(goals)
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

fn plan_extras(draft: &mut Draft, all: &Wanted) -> Result<(), AgentError> {
    let wanted = &all.files;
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
    let mut written = within(&draft.last.files, &draft.folder);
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
        if let (Some(wanted), None) = (group.wanted, old) {
            let settled = all.settled.get(&below(&group.base, name));
            let original = Original {
                title: format!("your file {}", shown(name)),
                base: &group.base,
                wanted,
                settled: settled
                    .map(|hash| (name.to_owned(), hash.clone()))
                    .into_iter()
                    .collect(),
                others: &[],
            };
            if update_original(draft, &original)? {
                continue;
            }
        }
        let outcome = settle(draft, &group)?;
        remember(draft, &group, &outcome);
    }
    Ok(())
}
