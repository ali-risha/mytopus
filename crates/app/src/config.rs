//! Settings of this computer, and what background work found out. Neither file holds a secret.
//!
//! Several Mytopus programs run at the same time, so both files are read again for each use and
//! only changed while holding a lock.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mytopus_agents::Source;
use mytopus_core::files;
use mytopus_core::ids::DeviceId;
use mytopus_core::membership::Membership;
use mytopus_core::op::Kind;
use mytopus_core::store::lock;
use mytopus_storage::Place;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{Answer, ApiError};
use crate::worker::Part;

const MAX_FILE: u64 = 16 << 20;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// What a connected agent gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    /// The person's rules and most useful facts in the agent's own instruction file.
    pub text: bool,
    pub skills: bool,
    pub tools: bool,
    /// Things that only this agent understands, such as its commands and themes.
    #[serde(default = "yes")]
    pub extras: bool,
    /// Open tasks and the last handoff at the start of each chat.
    pub start_note: bool,
    /// The agent uses the tools of Mytopus itself without asking the person each time. Settings
    /// from before this choice existed say nothing about it, and that means no.
    #[serde(default)]
    pub unasked: bool,
}

fn yes() -> bool {
    true
}

impl Default for Options {
    fn default() -> Self {
        Self {
            text: true,
            skills: true,
            tools: true,
            extras: true,
            start_note: true,
            unasked: true,
        }
    }
}

/// What Mytopus does with something new that it finds in the files of an agent, or that an agent
/// wants to save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// It counts at once. The person can undo it.
    Auto,
    /// It waits for the person.
    Ask,
    /// Mytopus leaves it alone.
    Off,
}

/// The person's choice for each kind of thing that agents have. Only the screens can change it,
/// never an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sync {
    pub facts: Mode,
    pub rules: Mode,
    pub skills: Mode,
    /// From the account at the maker of an agent, and from plugins.
    pub added_skills: Mode,
    /// Ready-made commands, as skills for the other agents.
    pub commands: Mode,
    pub tools: Mode,
    /// What only one agent understands.
    pub extras: Mode,
    /// Everything in the folders of areas.
    pub projects: Mode,
}

impl Default for Sync {
    fn default() -> Self {
        Self {
            facts: Mode::Auto,
            rules: Mode::Ask,
            skills: Mode::Ask,
            added_skills: Mode::Ask,
            commands: Mode::Ask,
            tools: Mode::Ask,
            extras: Mode::Ask,
            projects: Mode::Ask,
        }
    }
}

impl Sync {
    /// For something that belongs to the person or to the agent itself.
    pub fn of_kind(&self, kind: Kind) -> Mode {
        match kind {
            Kind::Fact => self.facts,
            Kind::Instruction => self.rules,
            Kind::Skill => self.skills,
            Kind::Tool => self.tools,
            _ => self.extras,
        }
    }

    pub(crate) fn of(&self, kind: Kind, from: &Source) -> Mode {
        match from {
            Source::Own => self.of_kind(kind),
            Source::Account | Source::Plugin(_) => self.added_skills,
            Source::Command => self.commands,
            Source::Project(_) => self.projects,
        }
    }
}

/// An agent that Mytopus does not know, with the folder that the person chose for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Custom {
    pub name: String,
    pub folder: PathBuf,
}

/// Who can open the brain, as far as the person knows. Every difference gives a notice, because it
/// could come from somebody who has stolen a computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownKeys {
    pub computers: BTreeSet<DeviceId>,
    /// Recovery kits, by the ids that they have as signers.
    pub kits: BTreeSet<DeviceId>,
}

impl KnownKeys {
    pub(crate) fn all_of(now: &Membership) -> Self {
        Self {
            computers: now.active().map(|(id, _)| id.clone()).collect(),
            kits: now.valid_kits().map(|(id, _)| id.clone()).collect(),
        }
    }

    /// The person has done something here that changes who belongs to the brain. They know what
    /// follows from it.
    pub(crate) fn learn(&mut self, before: &Membership, after: &Membership) {
        let [before, after] = [before, after].map(Self::all_of);
        for (known, old, new) in [
            (&mut self.computers, &before.computers, &after.computers),
            (&mut self.kits, &before.kits, &after.kits),
        ] {
            known.retain(|id| new.contains(id) || !old.contains(id));
            known.extend(new.difference(old).cloned());
        }
    }
}

/// `config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Where the encrypted copy is kept.
    pub place: Option<Place>,
    /// Name of the place's password in the keychain.
    pub place_secret: Option<String>,
    /// Folders on this computer and the areas they belong to.
    pub folders: BTreeMap<PathBuf, String>,
    /// Where those of them really are that the person named by a link. Agents may say either.
    pub real_folders: BTreeMap<PathBuf, PathBuf>,
    pub agents: BTreeMap<String, Options>,
    /// Agents that Mytopus has no connector for, with the names the person gave them.
    pub other_agents: BTreeMap<String, String>,
    /// The same, but with a folder that Mytopus may read.
    pub custom_agents: BTreeMap<String, Custom>,
    /// What comes in from the agents by itself.
    pub sync: Sync,
    pub theme: Theme,
    pub language: String,
    pub approve_on_each_computer: bool,
    /// The person has shown that they saved the recovery kit.
    pub kit_saved: bool,
    /// Missing only until somebody looks at the brain for the first time.
    pub known_keys: Option<KnownKeys>,
    /// The file was damaged, and the settings started again from the beginning.
    pub was_reset: bool,
    /// Things that say the same, and that the person wants to keep all the same.
    pub kept_doubles: BTreeSet<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            place: None,
            place_secret: None,
            folders: BTreeMap::new(),
            real_folders: BTreeMap::new(),
            agents: BTreeMap::new(),
            other_agents: BTreeMap::new(),
            custom_agents: BTreeMap::new(),
            sync: Sync::default(),
            theme: Theme::System,
            language: "en".into(),
            approve_on_each_computer: false,
            kit_saved: false,
            known_keys: None,
            was_reset: false,
            kept_doubles: BTreeSet::new(),
        }
    }
}

/// A file in the brain folder that needs attention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileProblem {
    pub path: String,
    pub message: String,
}

/// Something in the storage that the person has to know, even if it is gone a minute later.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alarm {
    /// The computer with this name exists twice.
    Twice(String),
    /// There were records that are not from the person's computers.
    Refused,
    /// The computer with this name was let in here, and is shut out again.
    Withdrawn(String),
}

impl Alarm {
    /// The id of its notice.
    pub fn id(&self) -> String {
        match self {
            Self::Twice(name) => format!("twice:{name}"),
            Self::Refused => "refused".into(),
            Self::Withdrawn(name) => format!("withdrawn:{name}"),
        }
    }
}

/// `status.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// When the copy was completely up to date.
    pub copied: Option<i64>,
    /// When somebody last tried to bring it up to date.
    pub copy_tried: i64,
    pub copy_problem: Option<ApiError>,
    /// Names of computers whose changes have not arrived completely.
    pub missing: Vec<String>,
    /// Texts and files that are neither on this computer nor in the copy.
    pub lost: Late,
    /// Files in the copy that need a key which others have and this computer does not.
    pub locked: Late,
    /// Names of computers that existed twice when the storage was last looked at.
    pub twice: Vec<String>,
    /// This computer is one of them, or was. Its copy can still be somewhere.
    pub is_copied: bool,
    /// Foreign records that were ignored then.
    pub refused: usize,
    /// Warnings about both. They stay until the person has seen them.
    pub alarms: BTreeSet<Alarm>,
    pub folder_problem: Option<ApiError>,
    pub files: Vec<FileProblem>,
    /// Agents whose files could not be brought up to date.
    pub agents: BTreeMap<String, ApiError>,
    /// When agents' chats were last looked at.
    pub chats_seen: i64,
    /// Agents whose chats could not be read.
    pub chats: BTreeMap<String, ApiError>,
    /// The history could not be written.
    pub history_problem: Option<ApiError>,
    /// The time of the newest change in the history.
    pub history_until: i64,
    /// So many erased things are certainly not in the history.
    pub history_erased: usize,
    /// Parts of the work in the background in which Mytopus itself made a mistake.
    pub(crate) broken: BTreeSet<Part>,
}

impl Status {
    /// Whether the person may set up this computer again although its brain can be used: there is a
    /// copy of it somewhere, or most likely it was removed and can't read that.
    pub fn may_set_up_again(&self) -> bool {
        self.is_copied || self.locked.is_overdue(self.copy_tried)
    }
}

/// Something that this computer needs and can't find. Mostly it is only on its way, because a cloud
/// drive copies the files in any order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Late {
    pub count: usize,
    /// When there were more of them than before.
    pub since: i64,
    /// So many of them the person knows about.
    pub known: usize,
}

impl Late {
    /// After this time, it is hardly on its way any more.
    const LONG: i64 = 30 * 60 * 1000;

    pub fn found(&mut self, count: usize, now: i64) {
        if count > self.count {
            self.since = now;
        }
        self.count = count;
        self.known = self.known.min(count);
    }

    /// Whether the person has to hear of it. `looked` is when somebody last looked for it.
    pub fn is_news(&self, looked: i64) -> bool {
        self.is_open() && self.is_overdue(looked)
    }

    /// Whether it will hardly come any more.
    pub fn is_overdue(&self, looked: i64) -> bool {
        self.count > 0 && looked - self.since >= Self::LONG
    }

    /// Whether there is something that the person does not know about.
    pub fn is_open(&self) -> bool {
        self.count > self.known
    }
}

trait Kept: Default + PartialEq + Serialize + DeserializeOwned {
    const FILE: &'static str;

    /// What to use when the file is damaged.
    fn after_damage() -> Self {
        Self::default()
    }
}

impl Kept for Config {
    const FILE: &'static str = "config.json";

    fn after_damage() -> Self {
        Self {
            was_reset: true,
            ..Self::default()
        }
    }
}

impl Kept for Status {
    const FILE: &'static str = "status.json";
}

/// A file that is far too large is damaged, too.
fn read_kept(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match files::read(path, MAX_FILE) {
        Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => Ok(Some(Vec::new())),
        other => other,
    }
}

fn load<T: Kept>(home: &Path) -> Answer<T> {
    let path = home.join(T::FILE);
    let data = read_kept(&path).map_err(|e| ApiError::file(&path, &e))?;
    Ok(match data {
        None => T::default(),
        Some(data) => serde_json::from_slice(&data).unwrap_or_else(|_| T::after_damage()),
    })
}

fn change<T: Kept, R>(home: &Path, work: impl FnOnce(&mut T) -> R) -> Answer<R> {
    let _lock = lock(&home.join("config.lock"), Duration::from_secs(10))?;
    let path = home.join(T::FILE);
    let failed = |e| ApiError::file(&path, &e);
    let data = read_kept(&path).map_err(failed)?;
    let old: Option<T> = data.as_ref().and_then(|d| serde_json::from_slice(d).ok());
    if let (Some(data), None) = (&data, &old) {
        // Somebody may want to look at it.
        let aside = path.with_extension("damaged.json");
        files::replace(&aside, data).map_err(failed)?;
    }
    let is_there = old.is_some();
    let old = old.unwrap_or_else(|| match data {
        Some(_) => T::after_damage(),
        None => T::default(),
    });
    let mut new = serde_json::to_value(&old)
        .and_then(serde_json::from_value::<T>)
        .expect("settings can be written and read");
    let result = work(&mut new);
    if new != old || !is_there {
        let text = serde_json::to_vec_pretty(&new).expect("settings are valid JSON");
        files::replace(&path, &text).map_err(failed)?;
    }
    Ok(result)
}

impl Config {
    /// Facts from agents wait for the person, or are not wanted. Mytopus can't know who has changed
    /// a file in the brain folder, so this counts there as well.
    pub fn asks_about_facts(&self) -> bool {
        self.sync.facts != Mode::Auto
    }

    pub fn load(home: &Path) -> Answer<Self> {
        load(home)
    }

    pub fn change<R>(home: &Path, work: impl FnOnce(&mut Self) -> R) -> Answer<R> {
        change(home, work)
    }

    /// The area a folder belongs to: that of the closest folder above it that the person named.
    /// Where a folder really is counts more than a link that leads to it.
    pub fn area_of(&self, folder: &Path) -> Option<&str> {
        let real = real_path(folder);
        real.and_then(|real| self.closest(&real))
            .or_else(|| self.closest(folder))
    }

    fn closest(&self, folder: &Path) -> Option<&str> {
        let real = self.real_folders.iter();
        let real = real.filter_map(|(link, real)| Some((real, self.folders.get(link)?)));
        let candidates = self.folders.iter().chain(real).filter(|(known, _)| {
            folder.starts_with(known) || (cfg!(windows) && starts_with_any_case(folder, known))
        });
        candidates
            .max_by_key(|(known, _)| known.components().count())
            .map(|(_, area)| area.as_str())
    }

    /// From now on these folders and no others belong to an area.
    pub fn set_folders(&mut self, area: &str, folders: Vec<PathBuf>) {
        self.folders.retain(|_, owner| owner != area);
        for folder in folders {
            match real_path(&folder).filter(|real| *real != folder) {
                Some(real) => self.real_folders.insert(folder.clone(), real),
                None => self.real_folders.remove(&folder),
            };
            self.folders.insert(folder, area.to_owned());
        }
        let folders = &self.folders;
        self.real_folders
            .retain(|link, _| folders.contains_key(link));
    }
}

/// Where a folder is when all links on the way are followed, or nothing if it is not there.
pub(crate) fn real_path(path: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    if !cfg!(windows) {
        return Some(real);
    }
    // Windows answers in a form that nobody else uses.
    let text = real.to_str()?;
    Some(match text.strip_prefix(r"\\?\UNC\") {
        Some(server) => format!(r"\\{server}").into(),
        None => text.strip_prefix(r"\\?\").unwrap_or(text).into(),
    })
}

/// Windows doesn't care about upper and lower case in paths, and agents write them differently.
fn starts_with_any_case(folder: &Path, known: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    lower(folder).starts_with(lower(known))
}

impl Status {
    /// What was found in the storage. Only what is worse than the last time gives a warning, so
    /// that one the person has closed does not come back at once.
    pub fn found(&mut self, twice: Vec<String>, refused: usize) {
        let new = twice.iter().filter(|name| !self.twice.contains(name));
        self.alarms.extend(new.cloned().map(Alarm::Twice));
        if refused > self.refused {
            self.alarms.insert(Alarm::Refused);
        }
        self.twice = twice;
        self.refused = refused;
    }

    pub fn load(home: &Path) -> Answer<Self> {
        load(home)
    }

    pub fn change<R>(home: &Path, work: impl FnOnce(&mut Self) -> R) -> Answer<R> {
        change(home, work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        assert_eq!(Config::load(&home).unwrap(), Config::default());
        Config::change(&home, |c| c.theme = Theme::Dark).unwrap();
        Config::change(&home, |c| {
            c.agents.insert("codex".into(), Options::default());
        })
        .unwrap();
        let config = Config::load(&home).unwrap();
        assert_eq!(config.theme, Theme::Dark);
        assert!(config.agents["codex"].extras && !config.was_reset);
    }

    /// Nobody gets a permission by an update that they did not give.
    #[test]
    fn older_settings_do_not_allow_anything() {
        let dir = tempfile::tempdir().unwrap();
        let old = r#"{"agents": {"codex": {"text": true, "skills": true, "tools": true,
            "extras": true, "start_note": true}}}"#;
        std::fs::write(dir.path().join("config.json"), old).unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert!(config.agents["codex"].start_note && !config.was_reset);
        assert!(!config.agents["codex"].unasked);
        Config::change(dir.path(), |c| c.theme = Theme::Dark).unwrap();
        assert!(!Config::load(dir.path()).unwrap().agents["codex"].unasked);
        assert!(Options::default().unasked, "a new connection has it ticked");
    }

    #[test]
    fn damaged_settings_start_again_and_say_so() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.json");
        std::fs::write(&file, "{\"theme\": \"dar").unwrap();
        assert!(Config::load(dir.path()).unwrap().was_reset);
        Config::change(dir.path(), |c| c.language = "ar".into()).unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert!(config.was_reset && config.language == "ar");
        let aside = std::fs::read_to_string(dir.path().join("config.damaged.json")).unwrap();
        assert_eq!(aside, "{\"theme\": \"dar");
    }

    #[test]
    fn warnings_stay_until_they_are_closed() {
        let mut status = Status::default();
        status.found(vec!["Desk".into()], 2);
        status.found(vec![], 0);
        let ids: Vec<String> = status.alarms.iter().map(Alarm::id).collect();
        assert_eq!(ids, ["twice:Desk", "refused"]);
        status.found(vec![], 2);
        status.alarms.clear();
        status.found(vec![], 2);
        assert!(status.alarms.is_empty(), "the person knows that already");
        status.found(vec![], 3);
        assert_eq!(status.alarms.len(), 1);
        let text = serde_json::to_string(&status).unwrap();
        assert_eq!(serde_json::from_str::<Status>(&text).unwrap(), status);
    }

    #[test]
    fn the_closest_folder_counts() {
        let root = if cfg!(windows) { "C:/code" } else { "/code" };
        let path = |rest: &str| PathBuf::from(format!("{root}{rest}"));
        let mut config = Config::default();
        config.folders.insert(path(""), "work".into());
        config.folders.insert(path("/site"), "projects/site".into());
        assert_eq!(config.area_of(&path("/site/src")), Some("projects/site"));
        assert_eq!(config.area_of(&path("/site-2")), Some("work"));
        assert_eq!(config.area_of(Path::new("/elsewhere")), None);
        let other_case = path("/SITE/src");
        let expected = if cfg!(windows) {
            "projects/site"
        } else {
            "work"
        };
        assert_eq!(config.area_of(&other_case), Some(expected));
    }
}
