//! The readable folder: everything in the brain as normal files that any editor can open.
//!
//! Mytopus writes the files and takes in what was changed in them. It can't know who changed a
//! file. That can be the person, but also a program. So changed facts count at once, like those
//! of an agent, and changed rules, skills and connections wait for the person.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

mod again;

pub use again::{Last, sync_again};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

use crate::blobs::MAX_BLOB;
use crate::body::{Body, FileRef};
use crate::files;
use crate::ids::{DeviceId, ItemId, OpId, VaultId, hex};
use crate::items::{BrainError, Draft, MAX_FILES, View, Who};
use crate::names::{check_rel_path, file_key, same_file_name, slug};
use crate::op::Kind;
use crate::spaces::is_space_id;
use crate::store::{Lock, Store, StoreError, lock, now_ms};
use crate::tasks::TaskState;

const CHECKOUT: &str = "checkout.json";
const START: &str = "START-HERE.md";
const START_TEXT: &str = "\
# Your brain

This folder is what your AI agents know about you and your work. Mytopus keeps it up to date.

You can read everything here with any program, and you can change it:

- `facts` are things worth knowing. Change, add or delete them as you like.
- `instructions` are rules for your agents, `skills` are things they can do, and `tools` are their
  connections to other programs. When one of these is changed here, Mytopus asks for your OK first.
- `tasks` and `handoffs` are for work that several agents share.

Please don't change the line that starts with `id:`. It tells Mytopus which entry a file belongs to.

Don't put this folder into a cloud drive. Mytopus makes an encrypted copy for that, see the app.
";

/// More files than this are not a brain folder any more.
const MAX_SCAN: usize = 50_000;
const MAX_DEPTH: usize = 12;
/// So many files may fail before Mytopus gives up until the next time.
const MAX_FAILED: usize = 30;
/// A file written so shortly before the last look could have changed again with the same time.
const TIME_IS_VAGUE_MS: i64 = 3_000;

#[derive(Debug, Error)]
pub enum FolderError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("The brain folder {0} can't be reached. Is a drive missing?")]
    Gone(PathBuf),
    #[error("There are too many files in the brain folder.")]
    TooMany,
}

/// Something the person should know about a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Path inside the folder. Empty if it is about the whole folder.
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Another Mytopus program is doing it at the moment.
    pub busy: bool,
    /// Changes that were taken into the brain.
    pub taken: usize,
    /// How many of them wait for the person.
    pub waiting: usize,
    /// Files that were written or removed.
    pub written: usize,
    /// Something could not be done yet, but nobody has to know that.
    pub unfinished: bool,
    pub problems: Vec<Problem>,
}

/// What was last written. Kept in `checkout.json`, outside of the folder.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Checkout {
    folder: PathBuf,
    /// Who has written this.
    #[serde(default)]
    owner: Option<Owner>,
    /// When this was saved, in milliseconds since 1970.
    saved: i64,
    files: BTreeMap<String, Note>,
    /// Files without a note that were there before this computer became a part of the brain, or
    /// before the notes were lost. The brain can have moved on since they were written.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    found: BTreeSet<String>,
    /// The brain that takes the place of this one, see [`hand_over`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<VaultId>,
}

/// A computer in a brain. When it is set up again, it gets a new id, also in the same brain.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Owner {
    vault: VaultId,
    device: DeviceId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Note {
    item: ItemId,
    /// Path inside a skill, for files other than the main one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part: Option<String>,
    /// The versions the file stands for.
    heads: Vec<OpId>,
    /// Says which content Mytopus wanted here. Empty after somebody else wrote the file.
    key: String,
    /// Hash of what is on the disk.
    hash: String,
    #[serde(flatten)]
    stat: Stat,
    /// This content waits for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting: Option<OpId>,
}

/// Size and time of the last change, in nanoseconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stat {
    size: u64,
    time: i64,
}

enum Source {
    Text(Vec<u8>),
    Blob(FileRef),
}

/// A file as it should be.
struct Wanted {
    item: ItemId,
    part: Option<String>,
    heads: Vec<OpId>,
    key: String,
    source: Source,
}

fn hash(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

const KINDS: [(Kind, &str); 7] = [
    (Kind::Fact, "facts"),
    (Kind::Instruction, "instructions"),
    (Kind::Skill, "skills"),
    (Kind::Tool, "tools"),
    (Kind::AgentFile, "agent-files"),
    (Kind::Task, "tasks"),
    (Kind::Handoff, "handoffs"),
];

fn kind_folder(kind: Kind) -> Option<&'static str> {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, f)| *f)
}

/// Kinds that are one Markdown file each.
fn is_markdown(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Fact | Kind::Instruction | Kind::Task | Kind::Handoff
    )
}

/// Kinds that can be deleted by deleting their file. It can be undone in the app.
fn may_vanish(kind: Kind) -> bool {
    matches!(kind, Kind::Fact | Kind::Task | Kind::Handoff)
}

/// What a path inside the folder means: area, kind and the rest.
fn meaning(path: &str) -> Option<(String, Kind, &str)> {
    let (first, rest) = path.split_once('/')?;
    let (space, rest) = if first == "projects" {
        let (name, rest) = rest.split_once('/')?;
        (format!("projects/{name}"), rest)
    } else {
        (first.to_owned(), rest)
    };
    let (folder, rest) = rest.split_once('/')?;
    let kind = KINDS.iter().find(|(_, f)| *f == folder)?.0;
    Some((space, kind, rest))
}

/// Path inside a skill, if this is one of its files other than the main one.
fn part_of(path: &str) -> Option<String> {
    let (_, kind, rest) = meaning(path)?;
    let (_, name) = rest.split_once('/')?;
    (kind == Kind::Skill && name != "SKILL.md").then(|| name.to_owned())
}

/// What a Markdown file says.
#[derive(Debug, Default, PartialEq, Eq)]
struct Parsed {
    id: Option<ItemId>,
    title: Option<String>,
    tags: Option<BTreeSet<String>>,
    state: Option<String>,
    text: String,
}

/// A text without empty lines around it, which people and editors add and remove.
fn plain(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.trim_start_matches('\n').trim_end().to_owned()
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.starts_with('"')
        && let Ok(text) = serde_json::from_str(value)
    {
        return text;
    }
    let single = value
        .strip_prefix('\'')
        .and_then(|v| v.strip_suffix('\''))
        .map(|v| v.replace("''", "'"));
    single.unwrap_or_else(|| value.trim_matches('"').to_owned())
}

/// Split a file into the lines between `---` at its start, and the text after them.
fn front_matter(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---\n")?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

impl Parsed {
    /// Read a file that a person may have edited, so be generous. `None` if it is not text.
    fn read(data: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(data).ok()?;
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let mut parsed = Self::default();
        let Some((head, body)) = front_matter(&text) else {
            parsed.text = plain(&text);
            return Some(parsed);
        };
        parsed.text = plain(body);
        // The front matter was there, so a missing line means that there are no tags.
        let mut tags = BTreeSet::new();
        let mut in_tags = false;
        for line in head.lines() {
            if in_tags && let Some(tag) = line.trim_start().strip_prefix("- ") {
                tags.insert(unquote(tag));
                continue;
            }
            in_tags = false;
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match name.trim() {
                "id" => parsed.id = ItemId::parse(&unquote(value)),
                "title" => parsed.title = Some(unquote(value)).filter(|t| !t.is_empty()),
                "state" => parsed.state = Some(unquote(value)),
                "tags" => {
                    in_tags = value.is_empty();
                    tags = serde_json::from_str(value).unwrap_or_else(|_| {
                        let list = value.trim_start_matches('[').trim_end_matches(']');
                        list.split(',').map(unquote).collect()
                    });
                }
                _ => {}
            }
        }
        tags.retain(|tag| !tag.is_empty());
        parsed.tags = Some(tags);
        Some(parsed)
    }

    /// Whether the file says the same as this content.
    fn says(&self, kind: Kind, body: &Body) -> bool {
        self.title.as_ref().is_none_or(|t| *t == body.name)
            && self.tags.as_ref().is_none_or(|t| *t == body.tags)
            && (kind != Kind::Task || self.state.as_ref().is_none_or(|s| *s == state_of(body)))
            && self.text == plain(&body.text)
    }
}

fn state_of(body: &Body) -> &str {
    body.field("state").unwrap_or("open")
}

/// Write an item as Markdown. The quoted texts are JSON, which is also valid YAML.
fn render(view: &View) -> Vec<u8> {
    let title = serde_json::to_string(&view.body.name).expect("a text is valid JSON");
    let mut text = format!("---\nid: {}\ntitle: {title}\n", view.id);
    if !view.body.tags.is_empty() {
        let tags = serde_json::to_string(&view.body.tags).expect("texts are valid JSON");
        text.push_str(&format!("tags: {tags}\n"));
    }
    if view.kind == Kind::Task {
        text.push_str(&format!("state: {}\n", state_of(&view.body)));
    }
    text.push_str("---\n\n");
    text.push_str(&plain(&view.body.text));
    text.push('\n');
    text.into_bytes()
}

/// The files of an item, relative to `stem`, which is its path without an ending. The main one
/// comes first.
fn files_of(view: &View, stem: &str) -> Vec<(String, Option<String>, Source)> {
    let body = &view.body;
    let text = || Source::Text(body.text.clone().into_bytes());
    match view.kind {
        Kind::Skill => {
            let others = body.files.iter().filter(|(path, _)| {
                check_rel_path(path).is_ok() && !same_file_name(path, "SKILL.md")
            });
            let others = others.map(|(path, file)| {
                let source = Source::Blob(file.clone());
                (format!("{stem}/{path}"), Some(path.clone()), source)
            });
            let main = (format!("{stem}/SKILL.md"), None, text());
            [main].into_iter().chain(others).collect()
        }
        Kind::Tool => vec![(format!("{stem}.json"), None, text())],
        Kind::AgentFile => {
            let content = body.files.get("content").cloned();
            vec![(
                stem.to_owned(),
                None,
                content.map_or_else(text, Source::Blob),
            )]
        }
        _ => vec![(format!("{stem}.md"), None, Source::Text(render(view)))],
    }
}

/// Path of an item without an ending and without a number.
fn stem_of(view: &View) -> Option<String> {
    let folder = kind_folder(view.kind)?;
    let body = &view.body;
    if !is_space_id(&body.space) {
        return None;
    }
    let name = match view.kind {
        Kind::AgentFile => {
            let agent = slug(body.field("agent").unwrap_or("other"));
            let path = format!("{agent}/{}", body.name);
            check_rel_path(&path).ok()?;
            path
        }
        Kind::Skill if check_rel_path(&body.name).is_ok() && !body.name.contains('/') => {
            body.name.clone()
        }
        _ => slug(&body.name),
    };
    Some(format!("{}/{folder}/{name}", body.space))
}

/// Everything that should be in the folder. An item keeps its file name as long as it fits.
fn wanted(views: &[View], notes: &BTreeMap<String, Note>) -> BTreeMap<String, Wanted> {
    let mut old: BTreeMap<&ItemId, BTreeSet<&str>> = BTreeMap::new();
    for (path, note) in notes.iter().filter(|(_, note)| note.part.is_none()) {
        old.entry(&note.item).or_default().insert(path);
    }
    let mut items: Vec<(&View, String)> = views
        .iter()
        .filter_map(|v| Some((v, stem_of(v)?)))
        .collect();
    items.sort_by_key(|(view, _)| (view.body.created, view.id.clone()));
    let mut used: HashSet<String> = HashSet::new();
    let mut places: Vec<(&View, String)> = Vec::new();
    let mut rest = Vec::new();
    let numbered = |stem: &str, max: u32| {
        let stem = stem.to_owned();
        let others = (2..max).map({
            let stem = stem.clone();
            move |n| format!("{stem}-{n}")
        });
        [stem].into_iter().chain(others)
    };
    for (view, stem) in items {
        let known = old.get(&view.id).and_then(|paths| {
            numbered(&stem, 100).find(|s| paths.contains(files_of(view, s)[0].0.as_str()))
        });
        match known {
            Some(stem) if used.insert(stem.to_lowercase()) => places.push((view, stem)),
            _ => rest.push((view, stem)),
        }
    }
    for (view, stem) in rest {
        let free = numbered(&stem, u32::MAX).find(|s| used.insert(s.to_lowercase()));
        places.extend(free.map(|stem| (view, stem)));
    }
    let mut result = BTreeMap::new();
    for (view, stem) in places {
        for (path, part, source) in files_of(view, &stem) {
            let key = match &source {
                Source::Text(text) => hash(text),
                Source::Blob(file) => file.blob.to_string(),
            };
            let file = Wanted {
                item: view.id.clone(),
                part,
                heads: view.heads.clone(),
                key,
                source,
            };
            result.insert(path, file);
        }
    }
    result
}

/// Say that another brain is about to take the place of the one that is here, and that the old one
/// is kept as a whole. Then the files that Mytopus wrote for the old one say nothing new. Without
/// this, everything that was left behind on purpose would come into the new brain through them.
///
/// Nobody else works with the folder as long as the result lives.
pub fn hand_over(home: &Path, next: &VaultId) -> Result<Lock, FolderError> {
    // Whoever works with it can wait for the brain itself, so longer than that takes.
    set_next(home, Some(next), Duration::from_secs(30))
}

/// The old brain stays after all.
pub fn stay(home: &Path) -> Result<(), FolderError> {
    set_next(home, None, Duration::from_secs(5)).map(drop)
}

fn set_next(home: &Path, next: Option<&VaultId>, wait: Duration) -> Result<Lock, FolderError> {
    let held = lock(&home.join("folder.lock"), wait)?;
    let path = home.join(CHECKOUT);
    let data = files::read(&path, 1 << 30).map_err(at(&path))?;
    let checkout = data.and_then(|data| serde_json::from_slice::<Checkout>(&data).ok());
    if let Some(mut checkout) = checkout.filter(|checkout| checkout.next.as_ref() != next) {
        checkout.next = next.cloned();
        let text = serde_json::to_vec(&checkout).expect("the notes are valid JSON");
        files::replace(&path, &text).map_err(at(&path))?;
    }
    Ok(held)
}

/// Bring the folder and the brain to the same state.
pub fn sync(store: &mut Store, dir: &Path) -> Result<Report, FolderError> {
    sync_with(store, dir, false)
}

/// Like [`sync`]. With `ask`, facts wait for the person like everything else that counts everywhere,
/// and they can't be deleted there.
pub fn sync_with(store: &mut Store, dir: &Path, ask: bool) -> Result<Report, FolderError> {
    let _lock = match lock(&store.dir().join("folder.lock"), Duration::ZERO) {
        Ok(lock) => lock,
        Err(StoreError::Busy) => {
            return Ok(Report {
                busy: true,
                ..Report::default()
            });
        }
        Err(e) => return Err(e.into()),
    };
    store.refresh()?;
    let mut run = Run::start(store, dir, ask)?;
    let result = run.take_in().and_then(|()| run.write_out());
    // Without the notes, everything that was done now would look new the next time.
    let report = run.finish()?;
    result.map(|()| report)
}

struct Run<'a> {
    store: &'a mut Store,
    dir: &'a Path,
    /// Facts wait for the person as well.
    ask: bool,
    checkout: Checkout,
    disk: BTreeMap<String, Stat>,
    /// Links are never followed, neither for reading nor for writing. In the form of [`file_key`].
    links: BTreeSet<String>,
    /// Files that can't be read or can't go into the brain. They are left as they are.
    blocked: BTreeSet<String>,
    /// How many files could not be written or removed.
    failed: usize,
    report: Report,
}

/// What happened to the files of one item.
#[derive(Default)]
struct Edit {
    changed: Vec<String>,
    missing: Vec<String>,
}

impl<'a> Run<'a> {
    fn start(store: &'a mut Store, dir: &'a Path, ask: bool) -> Result<Self, FolderError> {
        let data = files::read(&checkout_file(store), 1 << 30).map_err(at(store.dir()))?;
        let mut checkout: Checkout = data
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        if !dir.is_dir() {
            // A missing parent folder means a missing drive. Don't start a second folder there.
            if checkout.folder == dir && !dir.parent().is_some_and(Path::is_dir) {
                return Err(FolderError::Gone(dir.to_owned()));
            }
            files::private_dir(dir).map_err(at(dir))?;
            // The whole folder is gone. That is never meant as deleting everything.
            checkout.files.clear();
        }
        let owner = Owner {
            vault: store.vault().clone(),
            device: store.me().clone(),
        };
        let is_same_brain = checkout
            .owner
            .as_ref()
            .is_some_and(|o| o.vault == owner.vault);
        let mut left = None;
        if checkout.folder != dir || !is_same_brain {
            if checkout.folder == dir && checkout.next.as_ref() == Some(&owner.vault) {
                left = Some(std::mem::take(&mut checkout.files));
            }
            checkout = Checkout {
                folder: dir.to_owned(),
                ..Checkout::default()
            };
        }
        let is_new_here = checkout.owner.as_ref() != Some(&owner);
        checkout.owner = Some(owner);
        let mut run = Self {
            store,
            dir,
            ask,
            checkout,
            disk: BTreeMap::new(),
            links: BTreeSet::new(),
            blocked: BTreeSet::new(),
            failed: 0,
            report: Report::default(),
        };
        run.scan("", 0)?;
        match left {
            Some(notes) => run.leave_behind(notes),
            None if is_new_here => run.look_around(),
            None => {}
        }
        Ok(run)
    }

    /// The brain that these notes are about was put aside. A file that still is as Mytopus wrote it
    /// is brought to what the new brain says, or goes if that does not know it. Everything else was
    /// written by somebody, so it is looked at like any other file.
    fn leave_behind(&mut self, notes: BTreeMap<String, Note>) {
        let mut touched = BTreeSet::new();
        for (path, note) in &notes {
            let stat = self.disk.get(path).copied();
            if !stat.is_some_and(|stat| self.is_same(path, note, stat)) {
                touched.insert(note.item.clone());
            }
        }
        let notes = notes.into_iter();
        let notes = notes.filter(|(_, note)| !touched.contains(&note.item));
        self.checkout.files = notes.collect();
        self.checkout.found = self.disk.keys().cloned().collect();
    }

    /// This computer has just become a part of the brain, maybe once more, or its notes were lost.
    /// So the files that are here can be older than the brain.
    fn look_around(&mut self) {
        let items = &self.store.state().items;
        let is_known = |note: &Note| {
            items.get(&note.item).is_some_and(|item| {
                let mut versions = note.heads.iter().chain(&note.waiting);
                item.forgotten || versions.all(|op| item.version(op).is_some())
            })
        };
        // This computer could not send these any more. So the files are all that is left of them.
        let notes = self.checkout.files.values();
        let lost: BTreeSet<ItemId> = notes
            .filter(|note| !is_known(note))
            .map(|note| note.item.clone())
            .collect();
        // Files that were deleted before that say nothing about the brain.
        let disk = &self.disk;
        self.checkout
            .files
            .retain(|path, note| disk.contains_key(path) && !lost.contains(&note.item));
        self.checkout.found = disk.keys().cloned().collect();
    }

    fn full(&self, path: &str) -> PathBuf {
        path.split('/')
            .filter(|part| !part.is_empty())
            .fold(self.dir.to_owned(), |p, part| p.join(part))
    }

    fn problem(&mut self, path: &str, message: impl Into<String>) {
        self.report.problems.push(Problem {
            path: path.to_owned(),
            message: message.into(),
        });
    }

    /// Say what is wrong with a file and leave it alone.
    fn block(&mut self, path: &str, message: impl Into<String>) {
        if self.blocked.insert(path.to_owned()) {
            self.problem(path, message);
        }
    }

    fn scan(&mut self, folder: &str, depth: usize) -> Result<(), FolderError> {
        let full = self.full(folder);
        for entry in fs::read_dir(&full).map_err(at(&full))? {
            let entry = entry.map_err(at(&full))?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else {
                continue;
            };
            let path = if folder.is_empty() {
                name.to_owned()
            } else {
                format!("{folder}/{name}")
            };
            let kind = entry.file_type().map_err(at(&full))?;
            if kind.is_symlink() {
                self.links.insert(file_key(&path));
            } else if kind.is_dir() {
                if depth < MAX_DEPTH {
                    self.scan(&path, depth + 1)?;
                }
            } else if meaning(&path).is_some() {
                if self.disk.len() >= MAX_SCAN {
                    return Err(FolderError::TooMany);
                }
                let full = self.full(&path);
                let stat = stat(&full).map_err(at(&full))?;
                self.disk.extend(stat.map(|s| (path, s)));
            }
        }
        Ok(())
    }

    /// Whether a file still is what was noted.
    fn is_same(&mut self, path: &str, note: &Note, stat: Stat) -> bool {
        let seen_long_ago = stat.time / 1_000_000 + TIME_IS_VAGUE_MS < self.checkout.saved;
        if note.stat == stat && seen_long_ago {
            return true;
        }
        // If it can't be read now, for example because another program has it open, it is
        // left alone until the next time.
        self.data(path).is_none_or(|data| hash(&data) == note.hash)
    }

    /// Read a file. `None` if that is not possible, which the person is told.
    fn data(&mut self, path: &str) -> Option<Vec<u8>> {
        let message = match files::read(&self.full(path), MAX_BLOB as u64) {
            Ok(Some(data)) => return Some(data),
            Ok(None) => "This file disappeared while Mytopus was reading it.".to_owned(),
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                "This file is too large for the brain.".to_owned()
            }
            Err(e) => format!("This file can't be read: {e}"),
        };
        self.block(path, message);
        None
    }

    /// Read a text file. `None` if that is not possible, which the person is told.
    fn text(&mut self, path: &str) -> Option<String> {
        let text = String::from_utf8(self.data(path)?).ok();
        if text.is_none() {
            self.block(path, "This file is not a text file.");
        }
        text
    }

    /// Take the changes made in the folder into the brain.
    fn take_in(&mut self) -> Result<(), FolderError> {
        let mut edits: BTreeMap<ItemId, Edit> = BTreeMap::new();
        let mut missing = 0;
        for (path, note) in self.checkout.files.clone() {
            let edit = edits.entry(note.item.clone()).or_default();
            match self.disk.get(&path).copied() {
                Some(stat) if self.is_same(&path, &note, stat) => {}
                Some(_) => edit.changed.push(path),
                None => {
                    edit.missing.push(path);
                    missing += 1;
                }
            }
        }
        if missing > 5 && missing * 2 > self.checkout.files.len() {
            self.problem(
                "",
                "Most files in your brain folder were gone, so Mytopus put them back. To delete \
                 many things at once, please use the app.",
            );
            for edit in edits.values_mut() {
                self.checkout
                    .files
                    .retain(|path, _| !edit.missing.contains(path));
                edit.missing.clear();
            }
        }
        // The brain has no use for these any more. What was changed in them is new then.
        for (id, edit) in &edits {
            let item = self.store.state().items.get(id);
            let is_gone = item.is_none_or(|i| i.forgotten || i.waiting().is_empty())
                && self.store.view(&Who::Folder, id).is_none();
            if is_gone && item.is_none_or(|i| !i.forgotten) {
                for path in &edit.changed {
                    self.checkout.files.remove(path);
                }
            }
        }

        let mut new: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in self.disk.keys() {
            if self.checkout.files.contains_key(path) {
                continue;
            }
            let Some((space, kind, rest)) = meaning(path) else {
                continue;
            };
            // All files of a new skill belong together.
            let main = match (kind, rest.split_once('/')) {
                (Kind::Skill, Some((name, _))) => format!("{space}/skills/{name}/SKILL.md"),
                (Kind::Skill, None) => continue,
                _ => path.clone(),
            };
            new.entry(main).or_default().push(path.clone());
        }
        for (main, paths) in new {
            self.take_new(&main, &paths, &mut edits)?;
        }
        for (item, edit) in edits {
            self.take_edit(&item, &edit)?;
        }
        Ok(())
    }

    /// Take in a file that Mytopus did not write, or all files of a new skill.
    fn take_new(
        &mut self,
        main: &str,
        paths: &[String],
        edits: &mut BTreeMap<ItemId, Edit>,
    ) -> Result<(), FolderError> {
        // A further file for a skill that is already known.
        if let Some(note) = self.checkout.files.get(main) {
            let edit = edits.entry(note.item.clone()).or_default();
            edit.changed.extend(paths.iter().cloned());
            return Ok(());
        }
        let Some((space, kind, rest)) = meaning(main) else {
            return Ok(());
        };
        let rest = rest.to_owned();
        if !self.store.spaces().contains_key(&space) {
            let message = format!("There is no area “{space}”. Please make it in the app first.");
            self.block(&paths[0], message);
            return Ok(());
        }
        let mut draft = Draft::new(kind, &space, "", "");
        if is_markdown(kind) {
            let Some(stem) = rest.strip_suffix(".md").filter(|s| !s.contains('/')) else {
                return Ok(());
            };
            let Some(data) = self.data(main) else {
                return Ok(());
            };
            let Some(parsed) = Parsed::read(&data) else {
                self.block(main, "This file is not a text file.");
                return Ok(());
            };
            if let Some(id) = &parsed.id {
                match self.known_entry(main, id, kind, &parsed, edits)? {
                    Origin::SameEntry => {
                        draft.item = Some(id.clone());
                        // The old file is not a deletion then.
                        if let Some(edit) = edits.remove(id) {
                            for path in edit.missing {
                                self.checkout.files.remove(&path);
                            }
                        }
                    }
                    Origin::Unchanged => {
                        self.note(paths, id, None);
                        return Ok(());
                    }
                    Origin::Unclear => {
                        self.blocked.insert(main.to_owned());
                        return Ok(());
                    }
                    Origin::New => {}
                }
            }
            let first = parsed.text.lines().next().unwrap_or_default();
            let heading = first.strip_prefix("# ").map(str::to_owned);
            let title = parsed.title.or(heading);
            draft.name = title.unwrap_or_else(|| stem.replace('-', " "));
            draft.text = parsed.text;
            draft.tags = parsed.tags;
        } else if kind == Kind::Skill {
            let Some(root) = main.strip_suffix("SKILL.md") else {
                return Ok(());
            };
            if !paths.iter().any(|p| p == main) {
                return Ok(());
            }
            if paths.len() > MAX_FILES {
                self.block(
                    main,
                    "There are too many files in the folder of this skill.",
                );
                return Ok(());
            }
            let name = root.trim_end_matches('/').rsplit('/').next();
            draft.name = name.unwrap_or_default().to_owned();
            for path in paths {
                if path == main {
                    let Some(text) = self.text(path) else {
                        return Ok(());
                    };
                    draft.text = text;
                } else if let Some(name) = path.strip_prefix(root) {
                    let Some(data) = self.data(path) else {
                        return Ok(());
                    };
                    draft.files.insert(name.to_owned(), Some(data));
                }
            }
        } else if kind == Kind::Tool {
            let Some(stem) = rest.strip_suffix(".json").filter(|s| !s.contains('/')) else {
                return Ok(());
            };
            let Some(text) = self.json(main) else {
                return Ok(());
            };
            draft.name = stem.to_owned();
            draft.text = text;
        } else {
            let Some((agent, name)) = rest.split_once('/') else {
                return Ok(());
            };
            let Some(data) = self.data(main) else {
                return Ok(());
            };
            draft.name = name.to_owned();
            draft.fields.insert("agent".into(), Some(agent.to_owned()));
            set_content(&mut draft, data, false);
        }
        if !is_markdown(kind)
            && let Some(id) = self.known_by_name(&draft)
        {
            self.note(paths, &id, None);
            return Ok(());
        }
        self.save(draft, paths)
    }

    /// Skills, connections and files of agents don't say which entry they belong to, so there is
    /// only the name. If that entry has exactly this content, or had it before, the files only have
    /// to be brought up to date. They are no answer to a proposal that waits.
    fn known_by_name(&self, draft: &Draft) -> Option<ItemId> {
        let store = &*self.store;
        let agent = draft.fields.get("agent").and_then(Option::as_deref);
        let id = store.find_named(draft.kind, &draft.space, &draft.name, agent)?;
        store.view(&Who::Folder, &id)?;
        let is_same = |body: &Body| {
            let content = |path| body.files.get(path).and_then(|file| store.file(file));
            body.text == draft.text
                && body.files.len() == draft.files.len()
                && draft
                    .files
                    .iter()
                    .all(|(path, data)| content(path) == *data)
        };
        let versions = store.state().items.get(&id)?.versions.iter().rev();
        let mut bodies = versions.filter_map(|v| store.step(&id, &v.op)?.after);
        bodies.any(|body| is_same(&body)).then_some(id)
    }

    /// What a new file has to do with the entry whose id is in it.
    fn known_entry(
        &mut self,
        path: &str,
        id: &ItemId,
        kind: Kind,
        parsed: &Parsed,
        edits: &BTreeMap<ItemId, Edit>,
    ) -> Result<Origin, FolderError> {
        let Some(item) = self.store.state().items.get(id) else {
            return Ok(Origin::New);
        };
        let is_old = self.checkout.found.contains(path);
        if item.forgotten && is_old {
            // Somebody has erased it for good before this computer heard of it. So its file goes.
            return Ok(Origin::Unchanged);
        }
        if item.kind != kind || item.forgotten {
            return Ok(Origin::New);
        }
        let is_known = || {
            let versions = item.versions.iter().rev().map(|v| v.op.clone());
            let mut bodies = versions.filter_map(|op| self.store.step(id, &op)?.after);
            bodies.any(|body| parsed.says(kind, &body))
        };
        if self.store.view(&Who::Folder, id).is_none() {
            if !item.waiting().is_empty() {
                return Ok(Origin::New);
            }
            let is_there = |op: &OpId| item.version(op).is_some_and(|v| v.body.is_some());
            if item.tips().iter().any(is_there) {
                // Its text has not arrived from the storage yet.
                self.report.unfinished = true;
                return Ok(Origin::Unclear);
            }
            if is_old && is_known() {
                // It was deleted before this computer heard of it. The brain still has the text.
                return Ok(Origin::Unchanged);
            }
            if is_old {
                self.block(
                    path,
                    "The entry of this file was deleted, but the file has a text that your brain \
                     does not know. To keep it as a new entry, take out the line that starts with \
                     “id:”. Otherwise delete the file.",
                );
                return Ok(Origin::Unclear);
            }
            // Deleted before, for example by an editor that deletes a file and writes it again,
            // or by the person, who took it out of the recycle bin.
            if !self.may_vanish(kind) {
                return Ok(Origin::New);
            }
            return match self.store.restore(&Who::Folder, std::slice::from_ref(id)) {
                Ok(()) => Ok(Origin::SameEntry),
                Err(BrainError::Store(e)) => Err(e.into()),
                Err(_) => Ok(Origin::New),
            };
        }
        let mut files = self.checkout.files.iter().filter(|(_, n)| n.item == *id);
        if files.next().is_some() {
            // Its own file is gone, so this one was moved or renamed. Otherwise it is a copy.
            let moved = edits
                .get(id)
                .is_some_and(|e| !e.missing.is_empty() && e.changed.is_empty());
            return Ok(if moved {
                Origin::SameEntry
            } else {
                Origin::New
            });
        }
        // Mytopus does not know the file any more. If it has an earlier or the current text, it
        // only has to be brought up to date.
        Ok(if is_known() {
            Origin::Unchanged
        } else {
            Origin::New
        })
    }

    /// Take in changes to files that Mytopus wrote.
    fn take_edit(&mut self, id: &ItemId, edit: &Edit) -> Result<(), FolderError> {
        let Some(item) = self.store.state().items.get(id) else {
            return Ok(());
        };
        if (edit.changed.is_empty() && edit.missing.is_empty()) || item.forgotten {
            return Ok(());
        }
        let kind = item.kind;
        let notes = &self.checkout.files;
        let Some((main, note)) = notes
            .iter()
            .find(|(_, n)| n.item == *id && n.part.is_none())
            .map(|(path, note)| (path.clone(), note.clone()))
        else {
            return Ok(());
        };
        if edit.missing.contains(&main) {
            return self.take_deletion(id, kind, &main, edit);
        }

        // The content that the file was written from, and the current one.
        let from = note.waiting.as_ref().map_or_else(
            || item.content_at(&note.heads, self.store).map(|c| c.body),
            |op| self.store.step(id, op)?.after,
        );
        let is_from_heads = note.waiting.is_none() && from.is_some();
        let view = self.store.view(&Who::Folder, id);
        let Some(now) = view.as_ref().map(|v| v.body.clone()).or(from.clone()) else {
            return Ok(());
        };
        let from = from.unwrap_or_else(|| now.clone());
        let mut draft = Draft::new(kind, &now.space, &now.name, &now.text);
        draft.item = Some(id.clone());
        draft.heads = is_from_heads.then(|| note.heads.clone());
        draft.beside = true;
        for path in &edit.changed {
            if let Some(name) = part_of(path) {
                let Some(data) = self.data(path) else {
                    return Ok(());
                };
                draft.files.insert(name, Some(data));
                continue;
            }
            match kind {
                Kind::AgentFile => {
                    let Some(data) = self.data(path) else {
                        return Ok(());
                    };
                    set_content(&mut draft, data, now.files.contains_key("content"));
                }
                Kind::Tool | Kind::Skill => {
                    let text = match kind {
                        Kind::Tool => self.json(path),
                        _ => self.text(path),
                    };
                    let Some(text) = text else {
                        return Ok(());
                    };
                    draft.text = text;
                }
                _ => {
                    let Some(data) = self.data(path) else {
                        return Ok(());
                    };
                    let Some(parsed) = Parsed::read(&data) else {
                        self.block(path, "This file is not a text file.");
                        return Ok(());
                    };
                    if parsed.says(kind, &from) {
                        // Only the form is different, for example the line ends.
                        let stat = self.disk.get(path).copied();
                        if let (Some(note), Some(stat)) = (self.checkout.files.get_mut(path), stat)
                        {
                            note.hash = hash(&data);
                            note.stat = stat;
                        }
                        return Ok(());
                    }
                    set_state(&mut draft, &from, parsed.state.as_deref());
                    draft.name = parsed.title.unwrap_or(draft.name);
                    draft.tags = parsed.tags;
                    draft.text = parsed.text;
                }
            }
        }
        for path in &edit.missing {
            if let Some(name) = part_of(path) {
                draft.files.insert(name, None);
            }
        }
        self.save(draft, &edit.changed)?;
        if !edit.changed.iter().any(|path| self.blocked.contains(path)) {
            for path in &edit.missing {
                self.checkout.files.remove(path);
            }
        }
        Ok(())
    }

    /// Whether deleting its file deletes a thing, and writing it again brings it back.
    fn may_vanish(&self, kind: Kind) -> bool {
        may_vanish(kind) && !(self.ask && kind == Kind::Fact)
    }

    /// The main file of an item was deleted.
    fn take_deletion(
        &mut self,
        id: &ItemId,
        kind: Kind,
        main: &str,
        edit: &Edit,
    ) -> Result<(), FolderError> {
        for path in &edit.missing {
            self.checkout.files.remove(path);
        }
        let is_proposal = self.store.view(&Who::Folder, id).is_none();
        if !is_proposal && !self.may_vanish(kind) {
            self.problem(
                main,
                "This file was put back. Please use the app to delete this entry.",
            );
            return Ok(());
        }
        match self.store.delete(&Who::Folder, std::slice::from_ref(id)) {
            Ok(()) => self.report.taken += 1,
            Err(BrainError::Store(e)) => return Err(e.into()),
            Err(e) => self.problem(main, e.to_string()),
        }
        Ok(())
    }

    /// A connection is kept as readable JSON.
    fn json(&mut self, path: &str) -> Option<String> {
        let text = self.text(path)?;
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let is_valid = serde_json::from_str::<serde_json::Map<_, serde_json::Value>>(&text).is_ok();
        if !is_valid {
            self.block(path, "This file is not valid JSON.");
        }
        is_valid.then_some(text)
    }

    fn save(&mut self, mut draft: Draft, paths: &[String]) -> Result<(), FolderError> {
        draft.ask |= self.ask && draft.kind == Kind::Fact;
        let saved = match self.store.save(&Who::Folder, draft) {
            Ok(saved) => saved,
            Err(BrainError::Store(e)) => return Err(e.into()),
            Err(e) => {
                let message = match e {
                    BrainError::Secret(what) => format!(
                        "This file looks like it contains {what}, so it was not taken into the \
                         brain. Please remove it from the file."
                    ),
                    BrainError::Exists(_) => "There is already another entry with this name, so \
                                              this file was not taken into the brain."
                        .to_owned(),
                    e => e.to_string(),
                };
                // Say it once, but leave all of them alone.
                for path in paths {
                    if self.blocked.is_empty() || path == &paths[0] {
                        self.block(path, message.clone());
                    }
                    self.blocked.insert(path.clone());
                }
                return Ok(());
            }
        };
        if saved.version.is_some() {
            self.report.taken += 1;
            self.report.waiting += usize::from(saved.waiting);
        }
        let waiting = saved.version.filter(|_| saved.waiting);
        self.note(paths, &saved.id, waiting.as_ref());
        Ok(())
    }

    /// Remember files as they are on the disk now.
    fn note(&mut self, paths: &[String], id: &ItemId, waiting: Option<&OpId>) {
        for path in paths {
            let (Some(stat), Some(data)) = (self.disk.get(path).copied(), self.data(path)) else {
                continue;
            };
            let old = self.checkout.files.get(path);
            let note = Note {
                item: id.clone(),
                part: part_of(path),
                heads: old.map(|n| n.heads.clone()).unwrap_or_default(),
                key: String::new(),
                hash: hash(&data),
                stat,
                waiting: waiting.cloned(),
            };
            self.checkout.files.insert(path.clone(), note);
        }
    }

    /// Whether this content still waits for the person.
    fn still_waits(&self, note: &Note) -> bool {
        note.waiting.as_ref().is_some_and(|op| {
            let item = self.store.state().items.get(&note.item);
            item.is_some_and(|i| i.waiting().iter().any(|v| v.op == *op))
        })
    }

    /// Write what changed in the brain.
    fn write_out(&mut self) -> Result<(), FolderError> {
        let start = self.dir.join(START);
        if !start.exists()
            && let Err(e) = files::replace(&start, START_TEXT.as_bytes())
        {
            self.not_written(START, &e)?;
        }
        let views = readable(self.store, &Who::Folder);
        let wanted = wanted(&views, &self.checkout.files);
        // Remove old files first. A name that only differs in upper and lower case is the same
        // file on many computers.
        let old: Vec<String> = self
            .checkout
            .files
            .iter()
            .filter(|(path, note)| !wanted.contains_key(*path) && !self.still_waits(note))
            .map(|(path, _)| path.clone())
            .collect();
        for path in old {
            self.remove(&path)?;
        }
        for (path, file) in &wanted {
            self.write_file(path, file)?;
        }
        Ok(())
    }

    /// Go on without this file. Only if many of them fail, something bigger is wrong, such as a
    /// full disk.
    fn not_written(&mut self, path: &str, error: &io::Error) -> Result<(), FolderError> {
        self.failed += 1;
        if self.failed > MAX_FAILED {
            return Err(FolderError::Io {
                path: self.full(path),
                source: io::Error::new(error.kind(), error.to_string()),
            });
        }
        self.problem(path, format!("This file can't be written: {error}"));
        Ok(())
    }

    fn remove(&mut self, path: &str) -> Result<(), FolderError> {
        if self.blocked.contains(path) {
            return Ok(());
        }
        let full = self.full(path);
        let (Some(note), Some(stat)) = (
            self.checkout.files.remove(path),
            self.disk.get(path).copied(),
        ) else {
            return Ok(());
        };
        let erased = self
            .store
            .state()
            .items
            .get(&note.item)
            .is_some_and(|i| i.forgotten);
        // Changes that were not taken in yet stay, unless the person wanted all of it erased.
        if (erased || self.is_same(path, &note, stat))
            && self.is_as_seen(path, stat)
            && !self.is_behind_link(path)
        {
            if let Err(e) = files::remove(&full) {
                // Otherwise it would look like a new file the next time.
                self.checkout.files.insert(path.to_owned(), note);
                return self.not_written(path, &e);
            }
            self.disk.remove(path);
            self.report.written += 1;
            // Folders that are empty now. This fails for all others, which is what we want.
            for folder in full.ancestors().skip(1).take_while(|p| *p != self.dir) {
                if fs::remove_dir(folder).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Nobody wrote the file since it was scanned.
    fn is_as_seen(&self, path: &str, seen: Stat) -> bool {
        stat(&self.full(path)).is_ok_and(|now| now == Some(seen))
    }

    fn is_behind_link(&self, path: &str) -> bool {
        let ends = path.match_indices('/').map(|(i, _)| i).chain([path.len()]);
        ends.into_iter()
            .any(|end| self.links.contains(&file_key(&path[..end])))
    }

    fn write_file(&mut self, path: &str, file: &Wanted) -> Result<(), FolderError> {
        if self.blocked.contains(path) {
            return Ok(());
        }
        if self.is_behind_link(path) {
            self.problem(
                path,
                "There is a link in the brain folder. Mytopus does not write through links.",
            );
            return Ok(());
        }
        let seen = self.disk.get(path).copied();
        let note = self.checkout.files.get(path);
        if note.is_some_and(|note| self.still_waits(note)) {
            return Ok(());
        }
        let note_hash = note.map(|note| note.hash.clone());
        if seen.is_some()
            && let Some(note) = self.checkout.files.get_mut(path)
            && note.key == file.key
        {
            // Another version can have the same text.
            note.heads.clone_from(&file.heads);
            return Ok(());
        }
        let data = match &file.source {
            Source::Text(text) => text.clone(),
            Source::Blob(blob) => match self.store.file(blob) {
                Some(data) => data,
                // It has not arrived from the storage yet.
                None => {
                    self.report.unfinished = true;
                    return Ok(());
                }
            },
        };
        let new_hash = hash(&data);
        if seen.is_none() || note_hash.as_ref() != Some(&new_hash) {
            if seen.is_some_and(|seen| !self.is_as_seen(path, seen)) {
                // Somebody is writing it right now. Take that in the next time.
                self.report.unfinished = true;
                return Ok(());
            }
            let full = self.full(path);
            if full.is_dir() {
                self.problem(
                    path,
                    "This file can't be written, because there is a folder with the same name.",
                );
                return Ok(());
            }
            if let Err(e) = files::replace(&full, &data) {
                return self.not_written(path, &e);
            }
            self.report.written += 1;
        }
        let stat = match stat(&self.full(path)) {
            Ok(Some(stat)) => stat,
            Ok(None) => return Ok(()),
            Err(e) => return self.not_written(path, &e),
        };
        let note = Note {
            item: file.item.clone(),
            part: file.part.clone(),
            heads: file.heads.clone(),
            key: file.key.clone(),
            hash: new_hash,
            stat,
            waiting: None,
        };
        self.checkout.files.insert(path.to_owned(), note);
        Ok(())
    }

    fn finish(mut self) -> Result<Report, FolderError> {
        let Checkout { files, found, .. } = &mut self.checkout;
        found.retain(|path| !files.contains_key(path) && self.disk.contains_key(path));
        self.checkout.saved = now_ms();
        let path = checkout_file(self.store);
        let text = serde_json::to_vec(&self.checkout).expect("the notes are valid JSON");
        files::replace(&path, &text).map_err(at(&path))?;
        Ok(self.report)
    }
}

/// What a new file with the id of an entry is.
enum Origin {
    /// The file of this entry, moved, renamed or written again.
    SameEntry,
    /// The file of this entry with a text the brain knows, or of an entry that is gone for good.
    Unchanged,
    /// It is left alone for now.
    Unclear,
    /// A copy that somebody made, or an entry that does not exist any more.
    New,
}

fn checkout_file(store: &Store) -> PathBuf {
    store.dir().join(CHECKOUT)
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> FolderError {
    let path = path.to_owned();
    move |source| FolderError::Io { path, source }
}

/// `None` if there is no such file.
fn stat(path: &Path) -> io::Result<Option<Stat>> {
    let data = match fs::symlink_metadata(path) {
        Ok(data) if data.is_file() => data,
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(Some(stat_of(&data)))
}

fn stat_of(data: &fs::Metadata) -> Stat {
    let time = data.modified().ok();
    let time = time.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    Stat {
        size: data.len(),
        time: time.map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX)),
    }
}

/// Set the content of an agent's own file, which does not have to be text.
fn set_content(draft: &mut Draft, data: Vec<u8>, had_bytes: bool) {
    match String::from_utf8(data) {
        Ok(text) => {
            draft.text = text;
            if had_bytes {
                draft.files.insert("content".into(), None);
            }
        }
        Err(e) => {
            draft.text = String::new();
            draft.files.insert("content".into(), Some(e.into_bytes()));
        }
    }
}

/// Somebody may have changed the state of a task in its file.
fn set_state(draft: &mut Draft, from: &Body, state: Option<&str>) {
    let new = state
        .and_then(TaskState::parse)
        .filter(|s| draft.kind == Kind::Task && s.as_str() != state_of(from));
    // Only an agent can start working on a task.
    if let Some(new) = new.filter(|s| *s != TaskState::Claimed) {
        let fields = &mut draft.fields;
        fields.insert("state".into(), Some(new.as_str().into()));
        for name in ["claimed-by", "claimed-at", "claimed-until"] {
            fields.insert(name.into(), None);
        }
    }
}

fn readable(store: &Store, who: &Who) -> Vec<View> {
    let mut views = store.views(who);
    views.retain(|v| v.kind != Kind::Space);
    views
}

/// All readable files as they are now, for the history and for an export.
pub fn tree(store: &Store) -> BTreeMap<String, Vec<u8>> {
    let notes = files::read(&checkout_file(store), 1 << 30)
        .ok()
        .flatten()
        .and_then(|data| serde_json::from_slice::<Checkout>(&data).ok())
        .unwrap_or_default();
    wanted(&readable(store, &Who::Person), &notes.files)
        .into_iter()
        .filter_map(|(path, file)| {
            let data = match file.source {
                Source::Text(text) => text,
                Source::Blob(blob) => store.file(&blob)?,
            };
            Some((path, data))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_front_matter() {
        let read = |text: &str| Parsed::read(text.as_bytes()).unwrap();
        let tags = |list: &[&str]| Some(list.iter().map(|t| (*t).to_owned()).collect());
        let id = ItemId::random();
        let all = read(&format!(
            "---\nid: {id}\ntitle: \"A \\\"b\\\": c\"\ntags: [\"x\",\"y z\"]\nstate: done\n---\n\n\
             Text\n\nmore\n"
        ));
        assert_eq!(all.id, Some(id));
        assert_eq!(all.title.as_deref(), Some("A \"b\": c"));
        assert_eq!(all.tags, tags(&["x", "y z"]));
        assert_eq!(all.state.as_deref(), Some("done"));
        assert_eq!(all.text, "Text\n\nmore");
        // As people write it.
        let loose =
            "\u{feff}---\r\ntitle: It's mine: really\r\ntags: [a, 'b c']\r\n---\r\nText\r\n";
        let loose = read(loose);
        assert_eq!(loose.title.as_deref(), Some("It's mine: really"));
        assert_eq!(loose.tags, tags(&["a", "b c"]));
        assert_eq!(loose.text, "Text");
        let list = "---\ntags:\n  - a\n  - b\n---\nx";
        assert_eq!(read(list).tags, tags(&["a", "b"]));
        assert_eq!(read("---\n---\nx").text, "x");
        assert_eq!(read("---\ntitle: a\n---").text, "");
        assert_eq!(read("---\ntitle: a\n---\n---\nb").text, "---\nb");
        for plain in ["Just text", "---\nno end", "", "a\n---\nb\n---\n"] {
            let parsed = read(plain);
            assert_eq!(parsed.text, plain.trim_end());
            assert_eq!(parsed.tags, None);
        }
        assert!(Parsed::read(&[0xff, 0xfe]).is_none());
    }

    #[test]
    fn meaning_of_paths() {
        let known = |path: &str| meaning(path).map(|(s, k, r)| (s, k, r.to_owned()));
        assert_eq!(
            known("projects/my-site/skills/a/b.txt"),
            Some(("projects/my-site".into(), Kind::Skill, "a/b.txt".into()))
        );
        assert_eq!(
            known("personal/facts/x.md"),
            Some(("personal".into(), Kind::Fact, "x.md".into()))
        );
        for other in [
            "START-HERE.md",
            "x/y.md",
            "personal/notes/x.md",
            "projects/a/facts",
        ] {
            assert_eq!(known(other), None, "{other}");
        }
        assert_eq!(part_of("personal/skills/a/b/c.txt"), Some("b/c.txt".into()));
        assert_eq!(part_of("personal/skills/a/SKILL.md"), None);
        assert_eq!(part_of("personal/facts/a.md"), None);
    }
}
