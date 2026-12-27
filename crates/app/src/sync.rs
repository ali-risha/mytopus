//! Bringing in from the agents what is new, again and again: what they learned, and what the
//! person or an agent changed in skills, instructions and other files.
//!
//! For each kind, the person chooses in the settings whether it counts at once, waits for their
//! OK, or is left alone. Nothing comes in from an agent before they have looked once at what it
//! already knows. What they left out, refused or deleted never comes back by itself.
//!
//! What comes in stays apart: a thing only changes what has the same area and the same source, for
//! example the same plugin, and only what this agent may see. Otherwise somebody else's project
//! could change what counts everywhere. In all other cases, the person decides.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mytopus_agents::{Record, Reworded, Source};
use mytopus_core::body::{Body, How};
use mytopus_core::files;
use mytopus_core::ids::{ItemId, OpId, hex};
use mytopus_core::items::{BrainError, Draft, Saved, View, Who};
use mytopus_core::names::same_file_name;
use mytopus_core::op::Kind;
use mytopus_core::spaces::Space;
use mytopus_core::state::{Item, Version};
use mytopus_core::store::{Lock, Store, lock};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agents::{Thing, sense_of};
use crate::brief::{SKILL_FILE, extra_data, visible};
use crate::config::{Config, Mode, Status};
use crate::error::{Answer, ApiError};
use crate::show::ShownSource;
use crate::{Brain, Inner};

const FILE: &str = "taken.json";
const LARGEST: u64 = 64 << 20;
/// So many come in at once. In between, others can use the notes, for example to disconnect.
const AT_ONCE: usize = 50;
const KINDS: [Kind; 5] = [
    Kind::Fact,
    Kind::Instruction,
    Kind::Skill,
    Kind::Tool,
    Kind::AgentFile,
];

/// What was new the last time, by place and content.
pub(crate) type Found = BTreeSet<(String, String)>;

/// When to look again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// Something is new, but somebody may still be writing it.
    Soon,
    Later,
}

/// What became of the things in the files of agents on this computer: `taken.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Taken {
    /// The brain that this is about. Another one knows nothing of it.
    brain: String,
    /// Agents about which the person has decided, with the area for what they learn.
    reviewed: BTreeMap<String, String>,
    /// By [`Thing::place`].
    places: BTreeMap<String, Place>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Place {
    /// What was there when it was last dealt with, see [`Thing::sense`].
    sense: String,
    /// What it became in the brain, and the version that says the same.
    item: Option<ItemId>,
    version: Option<OpId>,
    /// The person does not want it.
    left: bool,
    /// The only area that it could go to then, see [`Thing::area`].
    area: Option<String>,
    /// If it belongs to the person: its files, with the SHA-256 of what `version` says.
    files: Files,
}

type Files = BTreeMap<PathBuf, String>;

/// What the person has decided about something in the files of an agent.
pub(crate) struct Decided {
    pub place: String,
    pub sense: String,
    /// See [`Thing::area`].
    pub area: Option<String>,
    /// See [`Thing::on_disk`].
    pub files: Files,
    /// What it became. Nothing if the person does not want it.
    pub item: Option<(ItemId, Option<OpId>)>,
}

fn hold(home: &Path, wait: Duration) -> Answer<Lock> {
    Ok(lock(&home.join("taken.lock"), wait)?)
}

impl Taken {
    fn read(home: &Path) -> Answer<Self> {
        let path = home.join(FILE);
        let data = files::read(&path, LARGEST).map_err(|e| ApiError::file(&path, &e))?;
        // Without it, the person looks at everything once more. Nothing is lost.
        Ok(data
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default())
    }

    fn write(&self, home: &Path) -> Answer<()> {
        let path = home.join(FILE);
        let text = serde_json::to_vec(self).expect("this is valid JSON");
        files::replace(&path, &text).map_err(|e| ApiError::file(&path, &e))
    }

    pub fn load(home: &Path, store: &Store) -> Answer<Self> {
        let brain = store.vault().to_string();
        let taken = Self::read(home)?;
        Ok(if taken.brain == brain {
            taken
        } else {
            Self {
                brain,
                ..Self::default()
            }
        })
    }

    pub fn is_reviewed(&self, agent: &str) -> bool {
        self.reviewed.contains_key(agent)
    }

    /// The person did not want what is at this place.
    pub fn is_left(&self, place: &str) -> bool {
        self.places.get(place).is_some_and(|place| place.left)
    }

    /// The person has looked at what an agent knows, and has decided about it.
    pub fn review(
        home: &Path,
        store: &Store,
        agent: &str,
        area: &str,
        decided: Vec<Decided>,
    ) -> Answer<()> {
        let _lock = hold(home, Duration::from_secs(20))?;
        let mut taken = Self::load(home, store)?;
        taken.reviewed.insert(agent.into(), area.into());
        for new in decided {
            let now = Now {
                place: new.place,
                sense: new.sense,
                area: new.area,
                files: new.files,
            };
            match new.item {
                Some((id, version)) => taken.set(now, id, version),
                None => taken.leave(now),
            }
        }
        taken.write(home)
    }

    /// The agent is not connected any more. If it is again, the person looks at it again.
    pub fn forget_agent(home: &Path, agent: &str) -> Answer<()> {
        if !home.join(FILE).exists() {
            return Ok(());
        }
        let _lock = hold(home, Duration::from_secs(20))?;
        let mut taken = Self::read(home)?;
        if taken.reviewed.remove(agent).is_some() {
            taken.write(home)?;
        }
        Ok(())
    }

    /// If one of two things that say the same is deleted, its files belong to the other one.
    /// Otherwise they would never get a newer text again. Returns whether there were any.
    fn follow_doubles(&mut self, store: &Store) -> bool {
        let mut has_changed = false;
        let mut views: Option<Vec<View>> = None;
        for place in self.places.values_mut().filter(|place| !place.left) {
            let (Some(id), Some(op)) = (&place.item, &place.version) else {
                continue;
            };
            if !is_gone(store, id) {
                continue;
            }
            let Some(item) = store.state().items.get(id) else {
                continue;
            };
            let Some(said) = store.step(id, op).and_then(|step| step.after) else {
                continue;
            };
            let views = views.get_or_insert_with(|| store.views(&Who::Person));
            let mut others = views.iter().filter(|view| view.kind == item.kind);
            let other = others.find_map(|view| {
                let other = store.state().items.get(&view.id)?;
                let mut versions = other.versions.iter().rev();
                let version = versions.find(|version| {
                    let step = store.step(&view.id, &version.op);
                    is_decided(store, other, &version.op)
                        && step
                            .and_then(|step| step.after)
                            .is_some_and(|body| says_exactly(item.kind, &said, &body))
                })?;
                Some((view.id.clone(), version.op.clone()))
            });
            if let Some((id, op)) = other {
                (place.item, place.version) = (Some(id), Some(op));
                has_changed = true;
            }
        }
        has_changed
    }

    /// Files of the person that say what an earlier version of this item says. They can be
    /// brought up to date, because nothing in them would get lost.
    pub fn settled(&self, store: &Store, view: &View) -> Files {
        let item = store.state().items.get(&view.id);
        let is_used = |place: &&Place| {
            let version = place.version.as_ref();
            place.item.as_ref() == Some(&view.id)
                && !place.left
                && item
                    .zip(version)
                    .is_some_and(|(item, op)| is_decided(store, item, op))
        };
        // As long as the person has to decide between two versions, neither goes anywhere.
        let places = self.places.values().filter(|_| view.conflict.is_empty());
        let files = places.filter(is_used).flat_map(|place| place.files.clone());
        files.collect()
    }

    /// If a file with instructions says what an earlier version of a rule says: the name of the
    /// rule, and both texts.
    pub fn newer(&self, store: &Store, agent: &str, thing: &Thing) -> Option<(String, Reworded)> {
        let place = self.places.get(&thing.place())?;
        if place.left || place.sense != thing.own_sense(agent) {
            return None;
        }
        let (id, version) = (place.item.as_ref()?, place.version.as_ref()?);
        let item = store.state().items.get(id)?;
        let mut views = visible(store, agent).into_iter();
        // As long as the person has to decide between two versions, neither goes anywhere.
        let now = views.find(|view| view.id == *id && view.conflict.is_empty())?;
        if !is_decided(store, item, version) {
            return None;
        }
        let before = store.step(id, version)?.after?.text.clone();
        let after = now.body.text.clone();
        let name = now.body.name.clone();
        (before.trim() != after.trim()).then_some((name, Reworded { before, after }))
    }

    /// `version` has to say the same as what is there now, because the files can be brought up to
    /// date from there.
    fn set(&mut self, now: Now, item: ItemId, version: Option<OpId>) {
        let files = match version {
            Some(_) => now.files,
            None => Files::new(),
        };
        let place = Place {
            sense: now.sense,
            item: Some(item),
            version,
            left: false,
            area: now.area,
            files,
        };
        self.places.insert(now.place, place);
    }

    /// This content can't come in. Another one may.
    fn skip(&mut self, now: Now) {
        let place = self.places.entry(now.place).or_default();
        place.sense = now.sense;
        place.files.clear();
    }

    fn leave(&mut self, now: Now) {
        let place = self.places.entry(now.place).or_default();
        place.sense = now.sense;
        place.files.clear();
        place.left = true;
    }
}

/// What is at a place right now, see [`Place`].
struct Now {
    place: String,
    sense: String,
    area: Option<String>,
    files: Files,
}

/// The person deleted, refused or erased it.
fn is_gone(store: &Store, id: &ItemId) -> bool {
    store.view(&Who::Person, id).is_none() && store.proposed(id).is_none()
}

/// Whether the person has decided about a version: it was used at some time, or they changed its
/// words when they said yes. If only another proposal has taken its place, nobody has seen it.
fn is_decided(store: &Store, item: &Item, op: &OpId) -> bool {
    let Some(place) = item.versions.iter().position(|v| v.op == *op) else {
        return false;
    };
    let is_used = |version: &Version| !version.waiting && !version.rejected;
    if item.versions.get(place).is_some_and(is_used) {
        return true;
    }
    let mut next = item.versions.iter().filter(|v| v.parents.contains(&place));
    next.any(|version| {
        let body = store.step(&item.id, &version.op).and_then(|s| s.after);
        is_used(version) && body.is_some_and(|body| body.by.how == How::Person)
    }) && item.versions.get(place).is_some_and(|v| !v.rejected)
}

/// Whether both are from the same place, for the same agents, and say exactly the same. Rules and
/// facts can have different names then.
fn says_exactly(kind: Kind, one: &Body, other: &Body) -> bool {
    let has_name = !matches!(kind, Kind::Fact | Kind::Instruction);
    one.space == other.space
        && one.files == other.files
        && one.fields == other.fields
        && match has_name {
            true => one.text == other.text && one.name == other.name,
            false => one.text.trim() == other.text.trim(),
        }
}

/// Whether everybody who may see the first area may see the second one, too.
fn is_as_closed(first: &Space, second: &Space) -> bool {
    first.id == second.id
        || second.all_agents
        || !first.all_agents && first.agents.is_subset(&second.agents)
}

/// Whether both come from the same: from the person or the agent itself, the account, one certain
/// plugin, or one certain project.
fn same_source(thing: &Thing, body: &Body) -> bool {
    match (ShownSource::of(&thing.from), ShownSource::of_body(body)) {
        (None, None) => true,
        (Some(a), Some(b)) => a.kind == b.kind && a.name == b.name,
        _ => false,
    }
}

/// Whether something in the brain says what the thing says. The person can have given it another
/// name.
fn says_the_same(store: &Store, thing: &Thing, sense: &str, body: &Body) -> bool {
    let agent = body.field("agent").unwrap_or_default();
    let now = sense_of(store, thing.kind, body);
    now == sense || now == Thing::sense(thing.kind, agent, &body.name, &thing.text, &thing.files)
}

impl Thing {
    /// Where it is. It stays the same when the content changes.
    pub fn place(&self) -> String {
        let mut parts = vec![format!("{:?}", self.kind)];
        if self.from == Source::Command {
            parts.push("command".into());
        }
        parts.push(self.path.to_string_lossy().into_owned());
        // Several of them can be in one file.
        if self.kind == Kind::Tool || self.kind == Kind::Fact && !self.is_alone {
            parts.push(self.title.clone());
        }
        if self.is_double {
            parts.push(self.text.clone());
        }
        let hash = Sha256::digest(serde_json::to_vec(&parts).unwrap_or_default());
        hex(&hash[..16])
    }
}

/// The versions of things in the brain, with what they say. Reading files takes time, so that is
/// only done where the rest fits.
struct Ever {
    versions: Vec<(ItemId, OpId, Kind, std::sync::Arc<Body>)>,
}

impl Ever {
    fn new(store: &Store) -> Self {
        let mut versions = Vec::new();
        for kind in KINDS {
            let some = store.ever(&[kind]).into_iter();
            versions.extend(some.map(|(id, op, body)| (id, op, kind, body)));
        }
        Self { versions }
    }

    /// A version of this item that says just this and came after the one that was there before.
    /// Mytopus itself has written it there then. An older one would be a way back.
    fn written_since(
        &self,
        store: &Store,
        thing: &Thing,
        sense: &str,
        id: &ItemId,
        before: &OpId,
    ) -> Option<OpId> {
        let item = store.state().items.get(id)?;
        let before = item.version(before)?.at;
        let mut newer = self.versions.iter().filter(|(of, op, ..)| {
            let version = (of == id).then(|| item.version(op)).flatten();
            version.is_some_and(|v| v.at > before && !v.waiting && !v.rejected)
        });
        let found = newer.find(|(.., body)| says_the_same(store, thing, sense, body));
        found.map(|(_, op, ..)| op.clone())
    }

    /// Something that said just this at any time. It was dealt with then.
    fn find(&self, store: &Store, thing: &Thing, sense: &str) -> Before {
        let has_files = matches!(thing.kind, Kind::Skill | Kind::AgentFile);
        let fitting = self.versions.iter().rev().filter(|(_, _, kind, body)| {
            *kind == thing.kind
                && (!has_files
                    || body.name.to_lowercase() == thing.title.to_lowercase()
                        && (thing.kind == Kind::AgentFile
                            || body.text.trim_end() == thing.text.trim_end()))
                && sense_of(store, *kind, body) == sense
        });
        let mut result = Before::New;
        for (id, op, ..) in fitting {
            let view = store.view(&Who::Person, id);
            let Some(view) = view.or_else(|| store.proposed(id)) else {
                result = Before::Gone;
                continue;
            };
            let area = thing.area.as_ref();
            if same_source(thing, &view.body) && area.is_none_or(|area| *area == view.body.space) {
                return Before::Known(id.clone(), op.clone());
            }
        }
        result
    }

    /// The newest version of an item that says what the thing says, also if it waits.
    fn version_of(&self, store: &Store, thing: &Thing, sense: &str, id: &ItemId) -> Option<OpId> {
        let item = store.state().items.get(id)?;
        let mut own = self.versions.iter().rev().filter(|(of, op, ..)| {
            of == id && item.version(op).is_some_and(|version| !version.rejected)
        });
        let found = own.find(|(.., body)| says_the_same(store, thing, sense, body));
        found.map(|(_, op, ..)| op.clone())
    }

    /// Two computers can have brought in the same at the same time. If the person has deleted one
    /// of the two, the other one takes its place.
    fn twin(&self, store: &Store, thing: &Thing, area: &str, old: &str) -> Option<(ItemId, OpId)> {
        let mut fitting = self.versions.iter().rev().filter(|(id, _, kind, body)| {
            *kind == thing.kind
                && (*kind == Kind::Fact || same_file_name(&body.name, &thing.title))
                && store
                    .view(&Who::Person, id)
                    .is_some_and(|view| view.body.space == area && same_source(thing, &view.body))
        });
        let found = fitting.find(|(.., body)| sense_of(store, thing.kind, body) == old);
        found.map(|(id, op, ..)| (id.clone(), op.clone()))
    }

    fn learn(&mut self, store: &Store, kind: Kind, id: &ItemId, op: &OpId) {
        if let Some(body) = store.step(id, op).and_then(|step| step.after) {
            self.versions.push((id.clone(), op.clone(), kind, body));
        }
    }
}

/// What rules, facts and other texts in the brain said at some time. An agent that still has such
/// an earlier text has nothing new.
pub(crate) struct Earlier {
    versions: BTreeMap<String, Vec<(ItemId, OpId)>>,
}

impl Earlier {
    pub fn new(store: &Store) -> Self {
        let mut versions: BTreeMap<String, Vec<_>> = BTreeMap::new();
        // Two skills or files with the same name are never both in the brain anyway.
        let kinds = KINDS.into_iter();
        for kind in kinds.filter(|kind| !matches!(kind, Kind::Skill | Kind::AgentFile)) {
            for (id, op, body) in store.ever(&[kind]) {
                let sense = sense_of(store, kind, &body);
                versions.entry(sense).or_default().push((id, op));
            }
        }
        Self { versions }
    }

    /// Whether something that is still in the brain said this, and the person agreed to it.
    pub fn has(&self, store: &Store, agent: &str, thing: &Thing) -> bool {
        let same = self.versions.get(&thing.own_sense(agent));
        same.into_iter().flatten().any(|(id, op)| {
            let item = store.state().items.get(id);
            let is_same = |view: View| {
                let area = thing.area.as_ref();
                same_source(thing, &view.body) && area.is_none_or(|area| *area == view.body.space)
            };
            item.is_some_and(|item| is_decided(store, item, op))
                && store.view(&Who::Person, id).is_some_and(is_same)
        })
    }
}

/// Whether the brain has ever had something with the same content.
enum Before {
    New,
    /// In the same area and from the same source.
    Known(ItemId, OpId),
    /// The person does not want it any more.
    Gone,
}

/// Files of a thing as Mytopus writes them for an agent, by their names in its folder. An empty
/// name stands for the thing itself.
fn as_written(store: &Store, kind: Kind, body: &Body) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    if kind == Kind::Skill {
        files.insert(SKILL_FILE.to_owned(), body.text.clone().into_bytes());
        for (path, file) in &body.files {
            files.insert(path.clone(), store.file(file).unwrap_or_default());
        }
    } else {
        files.insert(String::new(), extra_data(store, body).unwrap_or_default());
    }
    files
}

/// If this is a copy from Mytopus that somebody has changed: what it is a copy of.
fn changed_copy(
    store: &Store,
    agent: &str,
    record: &Record,
    thing: &Thing,
) -> Option<(ItemId, Option<OpId>)> {
    if !matches!(thing.kind, Kind::Skill | Kind::AgentFile) {
        return None;
    }
    let ours = record.files.iter().filter_map(|(path, hash)| {
        let name = path.strip_prefix(&thing.path).ok()?;
        let name: Vec<_> = name.iter().map(|part| part.to_string_lossy()).collect();
        Some((name.join("/"), hash.clone()))
    });
    let ours: BTreeMap<String, String> = ours.collect();
    if ours.is_empty() {
        return None;
    }
    // It got one that it may see. In another area there can be one with the same name.
    let views = visible(store, agent).into_iter();
    let views = views.filter(|view| {
        view.kind == thing.kind
            && view.body.name.to_lowercase() == thing.title.to_lowercase()
            && (thing.kind != Kind::AgentFile || view.body.field("agent") == Some(agent))
    });
    let views: Vec<View> = views.collect();
    let versions = store.ever(&[thing.kind]).into_iter().rev();
    let mut versions = versions.filter(|(id, _, body)| {
        views.iter().any(|view| view.id == *id) && {
            let files = as_written(store, thing.kind, body).into_iter();
            let files = files.map(|(name, data)| (name, hex(&Sha256::digest(&data))));
            files.collect::<BTreeMap<_, _>>() == ours
        }
    });
    let version = versions.next().map(|(id, op, _)| (id, Some(op)));
    version.or_else(|| match &views[..] {
        [view] => Some((view.id.clone(), None)),
        _ => None,
    })
}

/// Some agents name the folder for the memories of a project like the folder of the project, with
/// `-` for everything that is not a letter or a digit. So what they learned there belongs to the
/// area of that folder.
pub(crate) fn area_of_memory<'a>(config: &'a Config, path: &Path) -> Option<&'a str> {
    let plain = |text: &str| -> String {
        let letters = text.chars();
        letters
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .to_lowercase()
    };
    let parts: Vec<String> = path
        .iter()
        .map(|part| plain(&part.to_string_lossy()))
        .collect();
    let fitting = config.folders.iter().filter_map(|(folder, area)| {
        let name = plain(&folder.to_string_lossy());
        let is_in = |part: &String| {
            part.strip_prefix(&name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        };
        // A short name such as `/a` would fit nearly everything.
        (name.len() > 3 && parts.iter().any(is_in)).then_some((name.len(), area))
    });
    fitting
        .max_by_key(|(length, _)| *length)
        .map(|(_, area)| area.as_str())
}

/// Whether trying again later could help.
fn is_ours(error: &BrainError) -> bool {
    matches!(error, BrainError::Store(_))
}

/// Something new from one agent.
struct News<'a> {
    agent: &'a str,
    record: &'a Record,
    place: String,
    sense: String,
    thing: Thing,
}

impl Inner {
    /// Bring in what is new in the files of connected agents.
    pub(crate) fn sync_agents(&self, brain: &mut Brain, last: &mut Found) -> Answer<Next> {
        let home = &self.places.home;
        let config = brain.config.clone();
        if config.agents.is_empty() {
            return Ok(Next::Later);
        }
        // Another computer may have brought in the same already, or the person refused it there.
        if config.place.is_some() && Status::load(home)?.copied.is_none() {
            return Ok(Next::Later);
        }
        let Ok(_lock) = hold(home, Duration::ZERO) else {
            return Ok(Next::Later);
        };
        // Maybe another brain has moved in in the meantime.
        brain.store.check_place()?;
        let mut taken = Taken::load(home, brain.store)?;
        let spaces = brain.store.spaces();
        // If the area for what an agent learns is gone, only the person can say where that goes.
        let count = taken.reviewed.len();
        taken.reviewed.retain(|_, area| spaces.contains_key(area));
        let has_followed = taken.follow_doubles(brain.store);
        if has_followed || taken.reviewed.len() != count {
            taken.write(home)?;
        }
        if has_followed {
            self.signal.changed();
        }
        let store = &*brain.store;
        let is_unwanted =
            |place: &&Place| place.left || place.item.as_ref().is_some_and(|id| is_gone(store, id));
        let unwanted = taken.places.values().filter(is_unwanted);
        let unwanted: BTreeSet<String> = unwanted.map(|place| place.sense.clone()).collect();

        let mut agents = Vec::new();
        for connector in self.agents_in(&config) {
            let id = connector.id();
            if config.agents.contains_key(id)
                && taken.is_reviewed(id)
                && connector.detect(&self.places.machine).installed
            {
                // What can't be read is said on the page of the agent.
                if let (Ok(things), Ok(connection)) =
                    (self.things(&config, &*connector), self.connection(id))
                {
                    agents.push((id.to_owned(), connection.record, things));
                }
            }
        }
        let mut news = Vec::new();
        for (agent, record, things) in &mut agents {
            for thing in things.drain(..) {
                let is_off = config.sync.of(thing.kind, &thing.from) == Mode::Off;
                let area = thing.area.as_ref();
                let has_place = area.is_none_or(|area| spaces.contains_key(area));
                if thing.problem.is_some() || is_off || !has_place {
                    continue;
                }
                let (place, sense) = (thing.place(), thing.own_sense(agent));
                let is_news = match taken.places.get(&place) {
                    Some(known) => !known.left && known.sense != sense,
                    None => !unwanted.contains(&sense),
                };
                if is_news {
                    news.push(News {
                        agent,
                        record,
                        place,
                        sense,
                        thing,
                    });
                }
            }
        }
        let now: Found = news
            .iter()
            .map(|new| (new.place.clone(), new.sense.clone()))
            .collect();
        let before = std::mem::replace(last, now);
        news.retain(|new| before.contains(&(new.place.clone(), new.sense.clone())));
        if news.is_empty() {
            return Ok(if last.is_empty() {
                Next::Later
            } else {
                Next::Soon
            });
        }

        let mut ever = Ever::new(brain.store);
        let mut done = BTreeSet::new();
        let mut result = Ok(());
        // The others stay in `last`, so they come in the next time.
        for new in news.into_iter().take(AT_ONCE) {
            let key = (new.place.clone(), new.sense.clone());
            last.remove(&key);
            // Two agents can read the same file.
            if done.insert(key) {
                result = take_in(brain, &config, &mut taken, &mut ever, new);
                if result.is_err() {
                    break;
                }
            }
        }
        taken.write(home)?;
        // Even if the brain knew all of it, files of the person may get a newer text now.
        self.signal.changed();
        result?;
        Ok(if last.is_empty() {
            Next::Later
        } else {
            Next::Soon
        })
    }
}

fn take_in(
    brain: &mut Brain,
    config: &Config,
    taken: &mut Taken,
    ever: &mut Ever,
    new: News,
) -> Answer<()> {
    let News {
        agent,
        record,
        place,
        sense,
        thing,
    } = new;
    let store = &mut *brain.store;
    let who = Who::Import {
        agent: agent.to_owned(),
    };
    let kind = thing.kind;
    let is_own = thing.from == Source::Own;
    let known = taken.places.get(&place).cloned().unwrap_or_default();
    let chosen = taken.reviewed.get(agent);
    let Some(area) = thing.area.as_ref().or(chosen).cloned() else {
        return Ok(());
    };
    let now = Now {
        place,
        sense,
        area: thing.area.clone(),
        files: thing.on_disk(),
    };

    let mut linked = known.item.map(|id| (id, known.version));
    // The person has given its folder to another area. What is in the old one stays as it is.
    let has_moved = linked.is_some() && now.area.is_some() && now.area != known.area;
    if has_moved {
        linked = None;
    }
    if let Some((id, version)) = &mut linked
        && is_gone(store, id)
        && let Some(twin) = ever.twin(store, &thing, &area, &known.sense)
    {
        (*id, *version) = (twin.0, Some(twin.1));
    }
    if linked.is_none() {
        match ever.find(store, &thing, &now.sense) {
            Before::Known(id, version) => {
                taken.set(now, id, Some(version));
                return Ok(());
            }
            Before::Gone => {
                taken.leave(now);
                return Ok(());
            }
            Before::New if has_moved => {}
            Before::New => linked = changed_copy(store, agent, record, &thing),
        }
    }

    let mut draft = thing.clone().draft(agent, &area);
    draft.ask = has_moved || config.sync.of(kind, &thing.from) == Mode::Ask;
    match draft.dry_run(&who) {
        Ok(reasons) => draft.ask |= !reasons.is_empty(),
        Err(error) if is_ours(&error) => return Err(error.into()),
        Err(_) => {
            taken.skip(now);
            return Ok(());
        }
    }

    if let Some((id, version)) = linked {
        let view = store.view(&Who::Person, &id);
        let is_used = view.is_some();
        let Some(view) = view.or_else(|| store.proposed(&id)) else {
            // The person deleted or refused it.
            taken.leave(now);
            return Ok(());
        };
        if says_the_same(store, &thing, &now.sense, &view.body) {
            let version = view.heads.last().cloned();
            taken.set(now, id, version);
            return Ok(());
        }
        let since = version.as_ref();
        let since = since.and_then(|v| ever.written_since(store, &thing, &now.sense, &id, v));
        if since.is_some() {
            taken.set(now, id, since);
            return Ok(());
        }
        let is_same = same_source(&thing, &view.body);
        if !is_same && !is_own {
            taken.skip(now);
            return Ok(());
        }
        let spaces = store.spaces();
        let is_in_place = spaces.get(&view.body.space).is_some_and(|space| {
            // The person can have moved it. But nothing goes where more agents can see it.
            let is_closed = || {
                spaces
                    .get(&area)
                    .is_some_and(|own| is_as_closed(space, own))
            };
            space.open_to(agent) && (space.id == area || thing.area.is_none() && is_closed())
        });
        draft.ask |= !(is_same && is_in_place);
        draft.item = Some(id.clone());
        draft.space.clone_from(&view.body.space);
        if kind != Kind::Fact {
            draft.name.clone_from(&view.body.name);
        }
        let item = store.state().items.get(&id);
        let base = version.filter(|op| item.is_some_and(|i| is_decided(store, i, op)));
        match base {
            _ if !is_used => draft.ask = true,
            Some(base) if view.heads != [base.clone()] && kind.needs_approval() => {
                // The person or somebody else has changed it since then, and nobody can put the two
                // together.
                draft.ask = true;
            }
            // What others changed since then stays, or the person decides.
            Some(base) => {
                draft.heads = Some(vec![base]);
                draft.beside = true;
            }
            None => draft.ask = true,
        }
    }
    let saved = match save(store, &who, draft, is_own) {
        // Its files are still on their way. The next look tries it again.
        Err(BrainError::NotHereYet) => return Ok(()),
        Err(error) if is_ours(&error) => return Err(error.into()),
        Err(_) => {
            taken.skip(now);
            return Ok(());
        }
        Ok(saved) => saved,
    };
    if let Some(version) = &saved.version {
        ever.learn(store, kind, &saved.id, version);
    }
    let known = || ever.version_of(store, &thing, &now.sense, &saved.id);
    let version = saved.version.or_else(known);
    taken.set(now, saved.id, version);
    Ok(())
}

/// Save something from an agent. If there is something else in its place, the person decides.
fn save(store: &mut Store, who: &Who, draft: Draft, is_own: bool) -> Result<Saved, BrainError> {
    let is_new = draft.item.is_none();
    let mut draft = draft;
    let mut result = store.save(who, draft.clone());
    if is_new && draft.kind == Kind::Instruction && matches!(result, Err(BrainError::Exists(_))) {
        // The same agent on another computer has instructions of its own.
        let members = &store.state().membership.members;
        let computer = members.get(store.me()).map(|me| me.name.clone());
        draft.name = format!("{} on {}", draft.name, computer.unwrap_or_default());
        result = store.save(who, draft.clone());
    }
    match result {
        // Two different things with one name. Only the person knows which one is right. But a
        // plugin must not take the place of what the person has.
        Err(BrainError::Exists(Some(twin))) if is_new && is_own => {
            draft.item = Some(twin);
            draft.ask = true;
            store.save(who, draft)
        }
        Err(BrainError::Changed) => {
            draft.heads = None;
            draft.beside = false;
            draft.ask = true;
            store.save(who, draft)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memories_of_a_project_go_to_its_area() {
        let mut config = Config::default();
        for (folder, area) in [
            ("/home/mia/bakery", "projects/bakery"),
            ("/home/mia/bakery/shop", "projects/shop"),
            ("/a", "projects/a"),
        ] {
            config.folders.insert(PathBuf::from(folder), area.into());
        }
        let area = |name: &str| {
            let path = format!("/home/mia/.claude/projects/{name}/memory/x.md");
            area_of_memory(&config, Path::new(&path)).map(str::to_owned)
        };
        assert_eq!(area("-home-mia-bakery").unwrap(), "projects/bakery");
        assert_eq!(area("-home-mia-bakery-shop").unwrap(), "projects/shop");
        assert_eq!(area("-home-mia-bakery-old").unwrap(), "projects/bakery");
        assert_eq!(area("-home-mia-bakery2"), None);
        assert_eq!(area("-a"), None);
        assert_eq!(area("-home-mia"), None);
    }
}
