//! What people and agents can do with the things in the brain.
//!
//! All rules about who may see and change what are here and in `spaces.rs`. The app, the
//! commands and the tools of the agents all go through these functions, so they can't differ.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use thiserror::Error;

use crate::body::{Author, Body, FileRef, How, merge};
use crate::ids::{DeviceId, Digest, ItemId, OpId};
use crate::names::{check_rel_path, file_key, same_file_name, slug};
use crate::op::{Action, Kind};
use crate::screen::{Screened, reason, reason_in_file, screen, was_hidden};
use crate::spaces::{Space, body_of};
use crate::state::{Contents, Item};
use crate::store::{Store, StoreError, Writer};

/// Longest title, in characters.
pub const MAX_NAME: usize = 200;
/// Longest text of one item, in bytes.
pub const MAX_TEXT: usize = 200_000;
pub const MAX_FILES: usize = 300;
/// All files of one item together, in bytes.
pub const MAX_FILES_TOTAL: usize = 20 << 20;
const MAX_FIELDS: usize = 100;
const MAX_FIELD: usize = 10_000;
const MAX_TAGS: usize = 30;

#[derive(Debug, Error)]
pub enum BrainError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("This was not found. It may have been deleted in the meantime.")]
    NotFound,
    #[error("This area does not exist, or it is not open to this agent.")]
    NoArea,
    #[error("Only the person can do this, in the Mytopus app.")]
    PersonOnly,
    #[error("This looks like it contains {0}. Mytopus does not keep passwords and keys.")]
    Secret(String),
    #[error("{0}")]
    TooLarge(String),
    #[error("This was changed by somebody else in the meantime.")]
    Changed,
    #[error("There is already something with this name.")]
    Exists(Option<ItemId>),
    #[error("It was changed again afterwards, so this one change can't be taken back alone.")]
    ChangedAgain,
    #[error("{0}")]
    Invalid(String),
    /// Nobody can say yes to files that nobody can see here yet.
    #[error(
        "Some files of this have not arrived on this computer yet. Please try again in a few \
         minutes."
    )]
    NotHereYet,
}

/// Who wants to do something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    /// The person, in the app or in a terminal.
    Person,
    /// An agent, with its own id for the current chat.
    Agent { id: String, session: String },
    /// Something the person picked from what an agent already knew.
    Import { agent: String },
    /// Somebody changed a file in the brain folder. That can be the person or a program.
    Folder,
}

impl Who {
    pub fn author(&self) -> Author {
        match self {
            Self::Person => Author::person(),
            Self::Agent { id, session } => Author::agent(id, Some(session)),
            Self::Import { agent } => Author::import(agent),
            Self::Folder => Author {
                how: How::Folder,
                agent: None,
                session: None,
            },
        }
    }

    /// Whether the person has seen and wanted exactly this.
    fn approves(&self) -> bool {
        matches!(self, Self::Person | Self::Import { .. })
    }

    fn may_see(&self, space: Option<&Space>) -> bool {
        match self {
            Self::Agent { id, .. } => space.is_some_and(|s| s.open_to(id)),
            _ => true,
        }
    }
}

/// One thing as it is now.
#[derive(Debug, Clone)]
pub struct View {
    pub id: ItemId,
    pub kind: Kind,
    pub body: Arc<Body>,
    /// The versions this stands for.
    pub heads: Vec<OpId>,
    pub at: i64,
    pub dev: DeviceId,
    /// Versions that don't fit together, newest last. Empty if there is nothing to decide.
    pub conflict: Vec<OpId>,
}

/// A version that waits for the person.
#[derive(Debug, Clone)]
pub struct Waiting {
    pub id: ItemId,
    pub kind: Kind,
    pub version: OpId,
    pub at: i64,
    pub dev: DeviceId,
    pub body: Arc<Body>,
    /// What is used at the moment. `None` if this would be new.
    pub now: Option<Arc<Body>>,
}

/// A new thing, or a new version of one.
#[derive(Debug, Clone)]
pub struct Draft {
    /// `None` makes a new one.
    pub item: Option<ItemId>,
    pub kind: Kind,
    pub space: String,
    pub name: String,
    pub text: String,
    /// `None` leaves the tags as they are.
    pub tags: Option<BTreeSet<String>>,
    /// Files to add or replace. `None` removes one. Files that are not named stay.
    pub files: BTreeMap<String, Option<Vec<u8>>>,
    /// Values to set. `None` removes one. Values that are not named stay.
    pub fields: BTreeMap<String, Option<String>>,
    /// The versions the writer has seen. If others are current now, nothing is saved.
    pub heads: Option<Vec<OpId>>,
    /// If others are current now, save it next to them instead. Then both are merged, or the
    /// person decides, as if they had been written at the same time.
    pub beside: bool,
    /// The person wants to keep it although it looks like it has a password in it.
    pub even_if_secret: bool,
    /// Let it wait for the person in any case, because they have not seen all of it yet.
    pub ask: bool,
    /// The person has chosen that this kind of thing from agents needs no OK. What looks odd
    /// still waits, and so does what builds on something that nobody has said yes to.
    pub no_need_to_ask: bool,
    /// The files are all that there are, so any other goes away.
    pub all_files: bool,
}

impl Draft {
    pub fn new(kind: Kind, space: &str, name: &str, text: &str) -> Self {
        Self {
            item: None,
            kind,
            space: space.to_owned(),
            name: name.to_owned(),
            text: text.to_owned(),
            tags: None,
            files: BTreeMap::new(),
            fields: BTreeMap::new(),
            heads: None,
            beside: false,
            even_if_secret: false,
            ask: false,
            no_need_to_ask: false,
            all_files: false,
        }
    }

    /// Change only some parts of an existing thing.
    pub fn of(view: &View) -> Self {
        Self {
            item: Some(view.id.clone()),
            heads: Some(view.heads.clone()),
            ..Self::new(
                view.kind,
                &view.body.space,
                &view.body.name,
                &view.body.text,
            )
        }
    }
}

/// What became of a [`Draft`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: ItemId,
    /// `None` if there was nothing new in it.
    pub version: Option<OpId>,
    /// It is only used after the person has said yes.
    pub waiting: bool,
    pub reasons: Vec<String>,
}

/// One entry of the list of what happened.
#[derive(Debug, Clone)]
pub struct Happened {
    pub id: ItemId,
    pub kind: Kind,
    pub version: OpId,
    pub at: i64,
    pub dev: DeviceId,
    pub by: Author,
    pub space: String,
    pub name: String,
    pub what: What,
    pub waiting: bool,
    pub rejected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Created,
    Changed,
    Deleted,
}

/// One version next to the one before it. `None` stands for a deletion, or for nothing yet.
#[derive(Debug, Clone)]
pub struct Step {
    pub after: Option<Arc<Body>>,
    pub before: Option<Arc<Body>>,
}

/// Something that could not be taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub id: ItemId,
    pub name: String,
}

fn newest_first(mut list: Vec<Happened>) -> Vec<Happened> {
    list.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then_with(|| b.version.as_str().cmp(a.version.as_str()))
    });
    list
}

/// Kinds where the name is what identifies a thing inside an area.
fn named(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Skill | Kind::Tool | Kind::AgentFile | Kind::Instruction | Kind::Space
    )
}

/// Agents may remove these by themselves. It can be undone.
fn agent_may_delete(kind: Kind) -> bool {
    matches!(kind, Kind::Fact | Kind::Task | Kind::Handoff)
}

/// Compare texts without caring about spaces and upper or lower case.
fn same_words(a: &str, b: &str) -> bool {
    let words = |text: &str| {
        text.split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    a.len().abs_diff(b.len()) <= a.len().max(b.len()) / 2 + 16 && words(a) == words(b)
}

/// Bring a title into one line. Without one, the beginning of the text is used.
fn clean_name(name: &str, text: &str) -> String {
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = line(name);
    if !name.is_empty() {
        return name;
    }
    let first = text
        .lines()
        .map(|l| line(l.trim_start_matches(['#', '-', '*', '>', ' '])))
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    match first.char_indices().nth(70) {
        Some((cut, _)) => format!("{}…", first[..cut].trim_end()),
        None => first,
    }
}

impl Draft {
    /// Whether sizes, names and contents are fine, without saving anything. Returns plain
    /// sentences that say what looks odd.
    pub fn dry_run(&self, who: &Who) -> Result<Vec<String>, BrainError> {
        self.clone().check(who).map(|odd| odd.reasons)
    }

    /// Check sizes, names and contents, and clean the texts.
    fn check(&mut self, who: &Who) -> Result<Odd, BrainError> {
        let too_large = |what: &str| Err(BrainError::TooLarge(what.to_owned()));
        if self.text.len() > MAX_TEXT {
            return too_large("This text is too long to be kept in one piece.");
        }
        if self.files.len() > MAX_FILES
            || self.files.values().flatten().map(Vec::len).sum::<usize>() > MAX_FILES_TOTAL
        {
            return too_large("These files are too large, or there are too many of them.");
        }
        if self.fields.len() > MAX_FIELDS
            || self
                .fields
                .iter()
                .any(|(k, v)| k.len() + v.as_ref().map_or(0, String::len) > MAX_FIELD)
            || self
                .tags
                .as_ref()
                .is_some_and(|t| t.len() > MAX_TAGS || t.iter().any(|t| t.len() > MAX_NAME))
        {
            return too_large("There are too many details in this.");
        }
        self.name = clean_name(&self.name, &self.text);
        if self.name.is_empty() {
            return Err(BrainError::Invalid(
                "Please write something first. This is empty.".into(),
            ));
        }
        if self.name.chars().count() > MAX_NAME {
            return too_large("This title is too long. Please use a shorter one.");
        }
        if self.kind == Kind::Skill
            && (check_rel_path(&self.name).is_err() || self.name.contains('/'))
        {
            self.name = slug(&self.name);
        }
        for path in self.files.keys() {
            check_rel_path(path)
                .map_err(|e| BrainError::Invalid(format!("{path} can't be used: {e}")))?;
        }
        let added = self.files.iter().filter(|(_, data)| data.is_some());
        check_names(self.kind, added.map(|(path, _)| path))?;

        let mut odd = Odd::default();
        let mut look = |text: &str| -> Result<Screened, BrainError> {
            let result = screen(text);
            if let Some(secret) = &result.secret
                && !(self.even_if_secret && *who == Who::Person)
            {
                return Err(BrainError::Secret(secret.clone()));
            }
            let reason = result.reason.iter().filter(|r| !odd.reasons.contains(r));
            odd.reasons.extend(reason.cloned().collect::<Vec<_>>());
            Ok(result)
        };
        let mut hidden = false;
        let mut clean = |text: &str| -> Result<String, BrainError> {
            let result = look(text)?;
            hidden |= result.hidden;
            Ok(result.text)
        };
        self.name = clean(&self.name)?;
        self.text = clean(&self.text)?;
        if let Some(tags) = &mut self.tags {
            *tags = tags
                .iter()
                .map(|tag| clean(tag))
                .collect::<Result<_, _>>()?;
        }
        for value in self.fields.values_mut().flatten() {
            *value = clean(value)?;
        }
        // Files stay as they are, because a script may need every character.
        for (path, data) in &self.files {
            look(path)?;
            if let Some(Ok(text)) = data.as_deref().map(std::str::from_utf8) {
                look(text)?;
            }
        }
        odd.hidden = hidden;
        Ok(odd)
    }
}

/// The first names of a list that can be very long.
pub fn some_of(names: &[&str]) -> String {
    const SHOWN: usize = 10;
    let list = names[..names.len().min(SHOWN)].join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => list,
        more => format!("{list} and {more} more"),
    }
}

/// What the person should know about a text before others read it.
#[derive(Debug, Default)]
struct Odd {
    /// Plain sentences that say what looks odd.
    reasons: Vec<String>,
    /// There were hidden characters in it. They are gone now.
    hidden: bool,
}

impl Store {
    /// One thing as this agent or person sees it.
    pub fn view(&self, who: &Who, id: &ItemId) -> Option<View> {
        self.view_item(&self.spaces(), who, self.state().items.get(id)?)
    }

    /// Everything this agent or person may see, newest first.
    pub fn views(&self, who: &Who) -> Vec<View> {
        let spaces = self.spaces();
        let items = self.state().items.values();
        let mut views: Vec<View> = items
            .filter_map(|item| self.view_item(&spaces, who, item))
            .collect();
        views.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        views
    }

    fn view_item(&self, spaces: &BTreeMap<String, Space>, who: &Who, item: &Item) -> Option<View> {
        if item.kind == Kind::Unknown {
            return None;
        }
        let current = item.current(self)?;
        let visible = match who {
            Who::Agent { id, .. } => {
                let concerns = match item.kind {
                    Kind::Space => false,
                    Kind::AgentFile => current.body.field("agent") == Some(id),
                    _ => true,
                };
                concerns
                    && !self.state().disputed.contains_key(&item.id)
                    && who.may_see(spaces.get(&current.body.space))
            }
            _ => true,
        };
        visible.then(|| View {
            id: item.id.clone(),
            kind: item.kind,
            body: current.body,
            heads: current.heads,
            at: current.at,
            dev: current.dev,
            conflict: current.conflict,
        })
    }

    /// Plain sentences that say what looks odd in something that waits, and what of it can't be
    /// seen. For a skill with many files, this takes a moment.
    pub fn reasons(&self, waiting: &Waiting) -> Vec<String> {
        let mut reasons = self.odd_in(&waiting.body);
        reasons.extend(waiting.body.hidden.then(was_hidden));
        reasons.into_iter().collect()
    }

    fn odd_in(&self, body: &Body) -> BTreeSet<String> {
        let texts = [&body.name, &body.text].into_iter();
        let texts = texts.chain(&body.tags).chain(body.fields.values());
        let mut reasons: BTreeSet<String> = texts.filter_map(|text| reason(text)).collect();
        let (mut missing, mut unreadable) = (Vec::new(), Vec::new());
        for (path, file) in &body.files {
            let mut text = None;
            if let Some(data) = self.file(file) {
                text = String::from_utf8(data).ok().filter(|t| !t.contains('\0'));
                if text.is_none() {
                    unreadable.push(path.as_str());
                }
            } else {
                missing.push(path.as_str());
            }
            let odd = text
                .and_then(|text| reason_in_file(path, &text))
                .or_else(|| reason(path));
            reasons.extend(odd.map(|odd| format!("{path}: {odd}")));
        }
        if !missing.is_empty() {
            reasons.insert(format!(
                "Some files have not arrived on this computer yet: {}",
                some_of(&missing)
            ));
        }
        if !unreadable.is_empty() {
            reasons.insert(format!(
                "Mytopus can't show you these files, because they are not texts: {}",
                some_of(&unreadable)
            ));
        }
        reasons
    }

    /// All versions that there ever were of things of these kinds, also those that were replaced,
    /// refused or deleted. What was erased is not among them.
    pub fn ever(&self, kinds: &[Kind]) -> Vec<(ItemId, OpId, Arc<Body>)> {
        let items = self.state().items.values();
        let items = items.filter(|item| kinds.contains(&item.kind) && !item.forgotten);
        let versions = items.flat_map(|item| item.versions.iter().map(move |v| (item, v)));
        versions
            .filter_map(|(item, version)| {
                let body = body_of(self, version.body.as_ref())?;
                Some((item.id.clone(), version.op.clone(), body))
            })
            .collect()
    }

    /// Everything that waits for the person, oldest first.
    pub fn waiting(&self) -> Vec<Waiting> {
        let mut list = Vec::new();
        for item in self.state().items.values() {
            if item.kind == Kind::Unknown {
                continue;
            }
            for version in item.waiting() {
                let Some(body) = body_of(self, version.body.as_ref()) else {
                    continue;
                };

                list.push(Waiting {
                    id: item.id.clone(),
                    kind: item.kind,
                    version: version.op.clone(),
                    at: version.at,
                    dev: version.dev.clone(),
                    body,
                    now: item.current(self).map(|c| c.body),
                });
            }
        }
        list.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.version.cmp(&b.version)));
        list
    }

    /// How many decisions the person has to make.
    pub fn open_decisions(&self) -> usize {
        self.state()
            .items
            .values()
            .filter(|i| i.kind != Kind::Unknown)
            .map(|i| {
                let conflict = i.current(self).is_some_and(|c| !c.conflict.is_empty());
                i.waiting().len() + usize::from(conflict)
            })
            .sum()
    }

    /// Things the person deleted and can still bring back, newest first.
    pub fn deleted(&self) -> Vec<View> {
        let mut views: Vec<View> = self
            .state()
            .items
            .values()
            .filter(|i| i.kind != Kind::Unknown && !i.forgotten && i.waiting().is_empty())
            .filter_map(|item| {
                let tips = item.tips();
                let last = item.version(tips.last()?)?;
                if last.body.is_some() || item.current(self).is_some() {
                    return None;
                }
                Some(View {
                    id: item.id.clone(),
                    kind: item.kind,
                    body: item.content_before(last, self)?,
                    heads: tips,
                    at: last.at,
                    dev: last.dev.clone(),
                    conflict: Vec::new(),
                })
            })
            .collect();
        views.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        views
    }

    /// Everything that happened, newest first.
    pub fn happened(&self) -> Vec<Happened> {
        let items = self.state().items.values();
        newest_first(items.flat_map(|item| self.versions_of(item)).collect())
    }

    /// What happened to one thing, newest first.
    pub fn history(&self, id: &ItemId) -> Vec<Happened> {
        let item = self.state().items.get(id);
        newest_first(item.map_or_else(Vec::new, |item| self.versions_of(item)))
    }

    fn versions_of(&self, item: &Item) -> Vec<Happened> {
        if item.forgotten || item.kind == Kind::Unknown {
            return Vec::new();
        }
        let versions = item.versions.iter().filter_map(|version| {
            let before = item.content_before(version, self);
            let what = match (&version.body, &before) {
                (Some(_), None) => What::Created,
                (Some(_), Some(_)) => What::Changed,
                (None, _) => What::Deleted,
            };
            let body = match what {
                What::Deleted => before?,
                _ => body_of(self, version.body.as_ref())?,
            };
            let deleted_by = version.deleted_by.clone();
            Some(Happened {
                id: item.id.clone(),
                kind: item.kind,
                version: version.op.clone(),
                at: version.at,
                dev: version.dev.clone(),
                by: deleted_by.unwrap_or_else(|| body.by.clone()),
                space: body.space.clone(),
                name: body.name.clone(),
                what,
                waiting: version.waiting,
                rejected: version.rejected,
            })
        });
        versions.collect()
    }

    /// The content of one version, and what was in use before it.
    pub fn step(&self, id: &ItemId, op: &OpId) -> Option<Step> {
        let item = self.state().items.get(id)?;
        let version = item.version(op)?;
        Some(Step {
            after: body_of(self, version.body.as_ref()),
            before: item.content_before(version, self),
        })
    }

    /// A thing of a named kind, also if it is still waiting for the person. Files of agents only
    /// have to differ from other files of the same agent.
    pub fn find_named(
        &self,
        kind: Kind,
        space: &str,
        name: &str,
        agent: Option<&str>,
    ) -> Option<ItemId> {
        let fits = |body: &Body| {
            body.space == space
                && same_file_name(&body.name, name)
                && (kind != Kind::AgentFile || body.field("agent") == agent)
        };
        self.state()
            .items
            .values()
            .filter(|i| i.kind == kind && !i.forgotten)
            .find(|item| {
                item.current(self).is_some_and(|c| fits(&c.body))
                    || item
                        .waiting()
                        .iter()
                        .any(|v| body_of(self, v.body.as_ref()).is_some_and(|b| fits(&b)))
            })
            .map(|i| i.id.clone())
    }

    /// Save something new, or a new version.
    pub fn save(&mut self, who: &Who, mut draft: Draft) -> Result<Saved, BrainError> {
        if draft.kind == Kind::Unknown || (draft.kind == Kind::Space && *who != Who::Person) {
            return Err(BrainError::PersonOnly);
        }
        let odd = draft.check(who)?;
        self.write(|w| write_draft(w, who, draft, odd))
    }

    /// Delete things. This can be undone.
    pub fn delete(&mut self, who: &Who, ids: &[ItemId]) -> Result<(), BrainError> {
        self.write(|w| {
            for id in ids {
                let store = w.store();
                let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
                let (kind, tips) = (item.kind, item.tips());
                let waiting: BTreeSet<OpId> = item
                    .waiting()
                    .iter()
                    .flat_map(|v| item.proposals(&v.op))
                    .collect();
                let view = store.view(who, id);
                if matches!(who, Who::Agent { .. }) {
                    if view.is_none() {
                        return Err(BrainError::NotFound);
                    }
                    if !agent_may_delete(kind) {
                        return Err(BrainError::PersonOnly);
                    }
                } else {
                    for op in waiting {
                        w.add(Action::Reject {
                            item: id.clone(),
                            op,
                        })?;
                    }
                }
                if view.is_some() {
                    w.add(Action::Delete {
                        item: id.clone(),
                        kind,
                        parents: tips,
                        by: who.author(),
                    })?;
                }
            }
            Ok(())
        })
    }

    /// Bring deleted things back as they were.
    pub fn restore(&mut self, who: &Who, ids: &[ItemId]) -> Result<(), BrainError> {
        self.write(|w| {
            for id in ids {
                let store = w.store();
                let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
                if item.forgotten {
                    return Err(BrainError::NotFound);
                }
                if item.current(store).is_some() {
                    continue;
                }
                let tips = item.tips();
                let last = tips.last().and_then(|op| item.version(op));
                let body = last
                    .and_then(|v| item.content_before(v, store))
                    .ok_or(BrainError::NotFound)?;
                put(w, who, id, &tips, Body::clone(&body))?;
            }
            Ok(())
        })
    }

    /// Move things to another area.
    pub fn move_items(&mut self, who: &Who, ids: &[ItemId], to: &str) -> Result<(), BrainError> {
        if !matches!(who, Who::Person) {
            return Err(BrainError::PersonOnly);
        }
        self.write(|w| {
            if !w.store().spaces().contains_key(to) {
                return Err(BrainError::NoArea);
            }
            for id in ids {
                let view = w.store().view(who, id).ok_or(BrainError::NotFound)?;
                if view.kind == Kind::Space {
                    return Err(BrainError::NotFound);
                }
                if view.body.space != to {
                    let mut body = Body::clone(&view.body);
                    body.space = to.to_owned();
                    put(w, who, id, &view.heads, body)?;
                }
            }
            Ok(())
        })
    }

    /// The person says yes to a waiting version. With `text`, the person's own wording is saved.
    pub fn approve(
        &mut self,
        who: &Who,
        id: &ItemId,
        version: &OpId,
        text: Option<String>,
    ) -> Result<(), BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        self.write(|w| {
            let store = w.store();
            let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
            let found = item
                .waiting()
                .into_iter()
                .find(|v| v.op == *version)
                .ok_or(BrainError::Changed)?;
            let body = body_of(store, found.body.as_ref()).ok_or(BrainError::NotFound)?;
            check_arrived(store, &body)?;
            let tips = item.tips();
            let ancestors = item.before(version);
            let builds_on_current = tips.iter().all(|t| ancestors.contains(t));
            let same_text = text.as_ref().is_none_or(|t| *t == body.text);
            if builds_on_current && same_text {
                w.add(Action::Approve {
                    item: id.clone(),
                    op: version.clone(),
                })?;
                return Ok(());
            }
            // Something else became current in the meantime, or the person changed the wording.
            // The person saw what the result will be, so save exactly that.
            let mut parents = tips;
            parents.push(version.clone());
            let mut body = Body::clone(&body);
            if let Some(text) = text.filter(|_| !same_text) {
                body.text = own_words(&text)?;
                body.by = who.author();
                body.hidden = false;
            }
            let kind = item.kind;
            let body = w.add_body(&body)?;
            w.add(Action::Put {
                item: id.clone(),
                kind,
                parents,
                body,
                ok: true,
                hold: false,
            })?;
            Ok(())
        })
    }

    /// The person says no to a waiting version.
    pub fn reject(&mut self, who: &Who, id: &ItemId, version: &OpId) -> Result<(), BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        self.write(|w| {
            let item = w
                .store()
                .state()
                .items
                .get(id)
                .ok_or(BrainError::NotFound)?;
            if !item.waiting().iter().any(|v| v.op == *version) {
                return Err(BrainError::Changed);
            }
            for op in item.proposals(version) {
                w.add(Action::Reject {
                    item: id.clone(),
                    op,
                })?;
            }
            Ok(())
        })
    }

    /// The person decides between versions that don't fit together: one of them, or a new text.
    pub fn choose(
        &mut self,
        who: &Who,
        id: &ItemId,
        version: Option<&OpId>,
        text: Option<String>,
    ) -> Result<(), BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        self.write(|w| {
            let store = w.store();
            let view = store.view(who, id).ok_or(BrainError::NotFound)?;
            if view.conflict.is_empty() {
                return Err(BrainError::Changed);
            }
            let mut body = match version {
                Some(op) => {
                    let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
                    if !view.conflict.contains(op) {
                        return Err(BrainError::Changed);
                    }
                    let digest = item.version(op).and_then(|v| v.body.as_ref());
                    Body::clone(&*body_of(store, digest).ok_or(BrainError::NotFound)?)
                }
                None => Body::clone(&view.body),
            };
            if let Some(text) = text {
                body.text = own_words(&text)?;
                body.hidden = false;
            }
            put(w, who, id, &view.heads, body)
        })
    }

    /// Take back one change. Later changes to other parts of the thing stay.
    pub fn undo(&mut self, who: &Who, id: &ItemId, version: &OpId) -> Result<(), BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        self.write(|w| take_back(w, who, id, version))
    }

    /// Whether [`undo`](Self::undo) would work and change something.
    pub fn can_undo(&self, id: &ItemId, version: &OpId) -> bool {
        way_back(self, id, version).is_ok_and(|way| !matches!(way, WayBack::Nothing))
    }

    /// Something new that still waits for the person, so there is no [`view`](Self::view) of it.
    /// Shows the newest proposal.
    pub fn proposed(&self, id: &ItemId) -> Option<View> {
        let item = self.state().items.get(id)?;
        if item.kind == Kind::Unknown || item.current(self).is_some() {
            return None;
        }
        let waiting = item.waiting();
        let last = waiting.last()?;
        let mut heads = item.tips();
        heads.push(last.op.clone());
        Some(View {
            id: item.id.clone(),
            kind: item.kind,
            body: body_of(self, last.body.as_ref())?,
            heads,
            at: last.at,
            dev: last.dev.clone(),
            conflict: Vec::new(),
        })
    }

    /// Take back everything one agent did in one chat. Returns how many changes were taken back
    /// and what had to stay because somebody built on it.
    pub fn undo_session(
        &mut self,
        who: &Who,
        agent: &str,
        session: &str,
    ) -> Result<(usize, Vec<Left>), BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        let by_session = |author: &Author| {
            author.agent.as_deref() == Some(agent) && author.session.as_deref() == Some(session)
        };
        self.write(|w| {
            let mut undone = 0;
            let mut left = Vec::new();
            let mut work = Vec::new();
            {
                let store = w.store();
                for item in store.state().items.values().filter(|i| !i.forgotten) {
                    let from_session: BTreeSet<OpId> = item
                        .versions
                        .iter()
                        .filter(|v| !v.rejected)
                        .filter(|v| {
                            let by = v
                                .deleted_by
                                .clone()
                                .or_else(|| Some(body_of(store, v.body.as_ref())?.by.clone()));
                            by.as_ref().is_some_and(by_session)
                        })
                        .map(|v| v.op.clone())
                        .collect();
                    if !from_session.is_empty() {
                        work.push((item.id.clone(), from_session));
                    }
                }
            }
            for (id, versions) in work {
                let count = versions.len();
                match take_back_all(w, who, &id, &versions)? {
                    None => undone += count,
                    Some(name) => left.push(Left { id, name }),
                }
            }
            Ok((undone, left))
        })
    }

    /// Erase a thing for good, on every computer. Returns the contents that must disappear.
    pub fn forget(&mut self, who: &Who, id: &ItemId) -> Result<BTreeSet<Digest>, BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        self.write(|w| {
            let store = w.store();
            let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
            if item.kind == Kind::Space {
                return Err(BrainError::Invalid(
                    "An area can be removed in the list of areas.".into(),
                ));
            }
            let mut blobs = BTreeSet::new();
            for digest in item.versions.iter().filter_map(|v| v.body.as_ref()) {
                if let Some(body) = store.body(digest) {
                    blobs.extend(body.files.values().map(|f| f.blob.clone()));
                }
                blobs.insert(digest.clone());
            }
            w.add(Action::Forget {
                item: id.clone(),
                blobs: blobs.clone(),
            })?;
            Ok(blobs)
        })
    }

    /// Read one file of a skill or customization.
    pub fn file(&self, file: &FileRef) -> Option<Vec<u8>> {
        self.blobs().get(&file.blob).ok().flatten().map(|b| b.data)
    }
}

/// Write a new version that the person wants.
fn put(
    w: &mut Writer,
    who: &Who,
    id: &ItemId,
    parents: &[OpId],
    mut body: Body,
) -> Result<(), BrainError> {
    let item = w
        .store()
        .state()
        .items
        .get(id)
        .ok_or(BrainError::NotFound)?;
    let kind = item.kind;
    check_arrived(w.store(), &body)?;
    body.by = who.author();
    let body = w.add_body(&body)?;
    w.add(Action::Put {
        item: id.clone(),
        kind,
        parents: parents.to_vec(),
        body,
        ok: who.approves(),
        hold: false,
    })?;
    Ok(())
}

fn check_arrived(store: &Store, body: &Body) -> Result<(), BrainError> {
    if body.files.values().all(|f| store.blobs().has(&f.blob)) {
        return Ok(());
    }
    Err(BrainError::NotHereYet)
}

/// Whether these files can be next to each other in one folder on every computer.
fn check_names<'a>(kind: Kind, paths: impl Iterator<Item = &'a String>) -> Result<(), BrainError> {
    let mut known = BTreeSet::new();
    if kind == Kind::Skill {
        // That is the text of the skill.
        known.insert(file_key("SKILL.md"));
    }
    let paths: Vec<(String, &String)> = paths.map(|path| (file_key(path), path)).collect();
    for (key, path) in &paths {
        if !known.insert(key.clone()) {
            return Err(BrainError::Invalid(format!(
                "There are two files with the name {path}."
            )));
        }
    }
    for (key, path) in &paths {
        let mut folders = key.match_indices('/').map(|(end, _)| &key[..end]);
        if folders.any(|folder| known.contains(folder)) {
            return Err(BrainError::Invalid(format!(
                "{path} can't be used, because there is a file with the name of its folder."
            )));
        }
    }
    Ok(())
}

/// A text that the person wrote while deciding about a version.
fn own_words(text: &str) -> Result<String, BrainError> {
    if text.len() > MAX_TEXT {
        return Err(BrainError::TooLarge("This text is too long.".into()));
    }
    let result = screen(text);
    match result.secret {
        Some(secret) => Err(BrainError::Secret(secret)),
        None => Ok(result.text),
    }
}

fn write_draft(w: &mut Writer, who: &Who, draft: Draft, mut odd: Odd) -> Result<Saved, BrainError> {
    let store = w.store();
    let spaces = store.spaces();
    if draft.kind != Kind::Space
        && (!spaces.contains_key(&draft.space) || !who.may_see(spaces.get(&draft.space)))
    {
        return Err(BrainError::NoArea);
    }
    let is_agent = matches!(who, Who::Agent { .. });

    // Which thing is meant?
    let mut target = draft.item.clone();
    if named(draft.kind) && draft.kind != Kind::Space {
        let agent = match draft.fields.get("agent") {
            Some(agent) => agent.clone(),
            None => target
                .as_ref()
                .and_then(|id| store.view(who, id))
                .and_then(|view| view.body.field("agent").map(str::to_owned)),
        };
        let twin = store.find_named(draft.kind, &draft.space, &draft.name, agent.as_deref());
        match (&target, twin) {
            // For an agent, proposing the same skill again means a new version of it.
            (None, Some(twin)) if is_agent || *who == Who::Folder => target = Some(twin),
            (None, Some(twin)) => return Err(BrainError::Exists(Some(twin))),
            (Some(id), Some(twin)) if *id != twin => {
                // Two computers can have brought in the same at the same time. Both stay usable.
                let had_it = store.view(who, id).is_some_and(|view| {
                    view.body.space == draft.space && same_file_name(&view.body.name, &draft.name)
                });
                if !(had_it && matches!(who, Who::Import { .. })) {
                    return Err(BrainError::Exists(Some(twin)));
                }
            }
            _ => {}
        }
    }
    if target.is_none() && !named(draft.kind) && draft.files.is_empty() {
        let twins = store.views(who);
        let mut twins = twins
            .iter()
            .filter(|v| v.kind == draft.kind && v.body.space == draft.space);
        if draft.kind == Kind::Fact {
            for twin in twins.by_ref() {
                let same_name = same_words(&twin.body.name, &draft.name);
                // Agents often write the same down again. A person has a reason for a new title.
                let is_repeat = same_name || *who != Who::Person;
                if is_repeat && same_words(&twin.body.text, &draft.text) {
                    return Ok(Saved {
                        id: twin.id.clone(),
                        version: None,
                        waiting: false,
                        reasons: Vec::new(),
                    });
                }
                if is_agent && same_name {
                    return Err(BrainError::Exists(Some(twin.id.clone())));
                }
            }
        }
    }

    // What is there already?
    let mut base: Option<Arc<Body>> = None;
    let mut is_base_used = true;
    let mut parents = Vec::new();
    if let Some(id) = &target {
        let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
        if item.kind != draft.kind || item.forgotten {
            return Err(BrainError::NotFound);
        }
        let view = store.view(who, id);
        let waiting = item.waiting();
        let proposed = waiting
            .last()
            .and_then(|v| body_of(store, v.body.as_ref()))
            .filter(|b| who.may_see(spaces.get(&b.space)));
        if view.is_none() && proposed.is_none() {
            return Err(BrainError::NotFound);
        }
        // Saving something that waits also approves it, so it has to be what the person saw.
        if view.is_none()
            && *who == Who::Person
            && let Some(seen) = &draft.heads
            && store.proposed(id).is_none_or(|now| now.heads != *seen)
        {
            return Err(BrainError::Changed);
        }
        let outdated = draft
            .heads
            .as_ref()
            .zip(view.as_ref())
            .filter(|(seen, view)| **seen != view.heads)
            .map(|(seen, _)| seen);
        let earlier = match outdated {
            Some(seen) if draft.beside => {
                Some(item.content_at(seen, store).ok_or(BrainError::Changed)?)
            }
            Some(_) => return Err(BrainError::Changed),
            None => None,
        };
        parents = item.tips();
        base = view.map(|v| v.body);
        if let Some(earlier) = earlier {
            parents = earlier.heads;
            base = Some(earlier.body);
        } else if !who.approves() || draft.ask {
            // A new proposal takes the place of an older one.
            parents.extend(waiting.iter().map(|v| v.op.clone()));
            is_base_used = proposed.is_none();
            base = proposed.or(base);
        } else if base.is_none() {
            parents.extend(waiting.iter().map(|v| v.op.clone()));
            base = proposed;
        }
    }

    let mut body = base.as_deref().cloned().unwrap_or_default();
    body.space = draft.space;
    body.name = draft.name;
    body.text = draft.text;
    if let Some(tags) = draft.tags {
        body.tags = tags;
    }
    for (name, value) in &draft.fields {
        body.set_field(name, value.as_deref());
    }
    if draft.all_files {
        body.files.retain(|path, _| draft.files.contains_key(path));
    }
    let mut new_files = Vec::new();
    for (path, data) in draft.files {
        let Some(data) = data else {
            body.files.remove(&path);
            continue;
        };
        let known = body.files.get(&path).and_then(|f| store.file(f));
        if known.as_ref() != Some(&data) {
            new_files.push((path, data));
        }
    }
    if body.files.len() + new_files.len() > MAX_FILES {
        return Err(BrainError::TooLarge("There are too many files.".into()));
    }
    let mut paths: BTreeSet<&String> = body.files.keys().collect();
    paths.extend(new_files.iter().map(|(path, _)| path));
    check_names(draft.kind, paths.into_iter())?;
    if who.approves() || draft.no_need_to_ask {
        check_arrived(store, &body)?;
    }
    if !is_base_used {
        // Parts of what still waits come along. Nobody said yes to them yet.
        let known: BTreeSet<String> = odd.reasons.drain(..).collect();
        odd.reasons = known.union(&store.odd_in(&body)).cloned().collect();
    }
    let is_wanted = draft.no_need_to_ask && is_base_used && odd.reasons.is_empty();
    let is_approved = !draft.ask && (who.approves() || is_wanted);
    let unchanged = base.as_ref().is_some_and(|b| b.same_content(&body)) && new_files.is_empty();
    if let (true, Some(id)) = (unchanged, &target) {
        return Ok(Saved {
            id: id.clone(),
            version: None,
            waiting: false,
            reasons: Vec::new(),
        });
    }
    if base.is_none() {
        body.created = store.now();
    }
    body.by = who.author();
    body.hidden = odd.hidden;
    for (path, data) in new_files {
        let size = data.len() as u64;
        let blob = w.add_blob(data)?;
        body.files.insert(path, FileRef { blob, size });
    }

    let id = target.unwrap_or_else(ItemId::random);
    let hold = draft.ask || (!odd.reasons.is_empty() && !is_approved);
    let body = w.add_body(&body)?;
    let version = w.add(Action::Put {
        item: id.clone(),
        kind: draft.kind,
        parents,
        body,
        ok: is_approved,
        hold,
    })?;
    Ok(Saved {
        id,
        version: Some(version),
        waiting: (hold || draft.kind.needs_approval()) && !is_approved,
        reasons: odd.reasons,
    })
}

/// How one version can be taken back.
enum WayBack {
    /// It still waits for the person.
    Reject,
    /// Nothing came before it.
    Delete {
        kind: Kind,
        parents: Vec<OpId>,
    },
    Put {
        parents: Vec<OpId>,
        body: Box<Body>,
    },
    /// Later changes already took it back.
    Nothing,
}

/// Take back one version.
fn take_back(w: &mut Writer, who: &Who, id: &ItemId, op: &OpId) -> Result<(), BrainError> {
    match way_back(w.store(), id, op)? {
        WayBack::Reject => w.add(Action::Reject {
            item: id.clone(),
            op: op.clone(),
        })?,
        WayBack::Delete { kind, parents } => w.add(Action::Delete {
            item: id.clone(),
            kind,
            parents,
            by: who.author(),
        })?,
        WayBack::Put { parents, body } => return put(w, who, id, &parents, *body),
        WayBack::Nothing => return Ok(()),
    };
    Ok(())
}

fn way_back(store: &Store, id: &ItemId, op: &OpId) -> Result<WayBack, BrainError> {
    let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
    let version = item.version(op).ok_or(BrainError::NotFound)?;
    if item.forgotten || version.rejected {
        return Err(BrainError::NotFound);
    }
    if version.waiting {
        return Ok(WayBack::Reject);
    }
    let tips = item.tips();
    let before = item.content_before(version, store);
    if tips == [op.clone()] {
        return match before {
            Some(body) => Ok(WayBack::Put {
                parents: tips,
                body: Box::new(Body::clone(&body)),
            }),
            None if version.body.is_none() => Err(BrainError::NotFound),
            None => Ok(WayBack::Delete {
                kind: item.kind,
                parents: tips,
            }),
        };
    }
    // Something came after it. Take back only what this version changed.
    let own = body_of(store, version.body.as_ref()).ok_or(BrainError::ChangedAgain)?;
    let before = before.ok_or(BrainError::ChangedAgain)?;
    let now = item.current(store).ok_or(BrainError::ChangedAgain)?;
    if !now.conflict.is_empty() {
        return Err(BrainError::ChangedAgain);
    }
    let (result, clean) = merge(item.kind, &own, &now.body, &before);
    if !clean {
        return Err(BrainError::ChangedAgain);
    }
    if result.same_content(&now.body) {
        return Ok(WayBack::Nothing);
    }
    Ok(WayBack::Put {
        parents: now.heads,
        body: Box::new(result),
    })
}

/// Take back several versions of one item. Returns its name if somebody built on them in a way
/// that can't be separated.
fn take_back_all(
    w: &mut Writer,
    who: &Who,
    id: &ItemId,
    versions: &BTreeSet<OpId>,
) -> Result<Option<String>, BrainError> {
    let store = w.store();
    let item = store.state().items.get(id).ok_or(BrainError::NotFound)?;
    let waiting: Vec<OpId> = item
        .versions
        .iter()
        .filter(|v| v.waiting && versions.contains(&v.op))
        .map(|v| v.op.clone())
        .collect();
    let tips = item.tips();
    let last_good = item.current_without(store, versions);
    let now = item.current(store);
    let kind = item.kind;
    let name = now
        .as_ref()
        .map(|c| c.body.name.clone())
        .unwrap_or_default();
    let all_tips_from_session = tips.iter().all(|t| versions.contains(t));
    let touched = item
        .versions
        .iter()
        .any(|v| !v.waiting && versions.contains(&v.op));
    let one = versions.iter().find(|op| !waiting.contains(op)).cloned();
    let only_one = versions.len() - waiting.len() == 1;

    for op in waiting {
        w.add(Action::Reject {
            item: id.clone(),
            op,
        })?;
    }
    if !touched {
        return Ok(None);
    }
    if all_tips_from_session {
        match (last_good, now) {
            (Some(body), _) => put(w, who, id, &tips, Body::clone(&body))?,
            (None, Some(_)) => {
                w.add(Action::Delete {
                    item: id.clone(),
                    kind,
                    parents: tips,
                    by: who.author(),
                })?;
            }
            (None, None) => {}
        }
        return Ok(None);
    }
    match one {
        Some(op) if only_one => match take_back(w, who, id, &op) {
            Ok(()) => Ok(None),
            Err(BrainError::ChangedAgain) => Ok(Some(name)),
            Err(e) => Err(e),
        },
        _ => Ok(Some(name)),
    }
}
