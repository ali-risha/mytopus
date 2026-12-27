//! Saved chats.
//!
//! Each chat is one file: signed by the computer that wrote it, compressed, then encrypted. The
//! same bytes are kept on this computer and in the storage. A changed chat gets the next number,
//! and the file with the old number is deleted. Nothing readable is written to the disk, also not
//! the list of titles.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use thiserror::Error;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::chat::{Chat, Message, Role};
use crate::files;
use crate::ids::{ChatId, DeviceId, KeyId, OpId};
use crate::items::Who;
use crate::keys::KeyError;
use crate::membership::Member;
use crate::op::{Action, FORMAT, message};
use crate::pack::{open_with, pad};
use crate::remote::{Remote, RemoteError};
use crate::ring::Ring;
use crate::screen::redact;
use crate::search::{Counts, Query};
use crate::spaces::{ChatMode, PERSONAL, Space};
use crate::store::{Store, StoreError, lock};
use crate::sync::checked_storage;

const PREFIX: &str = "chats/";
/// Largest file of one chat.
const MAX_SEALED: u64 = 24 << 20;
/// Largest text of one chat after unpacking.
const MAX_UNPACKED: u64 = 40 << 20;
/// How much text of one chat is kept, in bytes. The beginning of a longer one is left out.
const MAX_KEPT: usize = 12 << 20;
const MAX_MESSAGE: usize = 100_000;
/// Output of tools is mostly long and of little use later.
const MAX_TOOL_MESSAGE: usize = 2_000;
/// In a summary, the first request and the last answer are cut to this many bytes.
const MAX_SUMMARY: usize = 4_000;
/// How much of a chat goes into the text for another agent.
const MAX_CONTINUE: usize = 24_000;
/// Chats that are sent or fetched before the list is written again.
const BATCH: usize = 32;
const BATCH_BYTES: u64 = 64 << 20;
/// Files that are sent or fetched at the same time.
const TRANSFERS: usize = 4;

#[derive(Debug, Error)]
pub enum ChatError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("A saved chat can't be used: {0}")]
    Io(#[from] io::Error),
    #[error("The storage has a problem: {0}")]
    Remote(#[from] RemoteError),
    #[error("A key can't be used: {0}")]
    Key(#[from] KeyError),
    #[error("This computer has not received the newest key yet.")]
    NoKey,
    #[error("This chat was not found. It may have been erased.")]
    NotFound,
    #[error("Only the person can do this, in the Mytopus app.")]
    PersonOnly,
}

/// What the list of chats shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInfo {
    pub id: ChatId,
    pub agent: String,
    /// The agent's own id for this chat.
    pub session: String,
    pub title: String,
    pub area: String,
    /// The person chose the area. Otherwise it follows from the folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(default)]
    pub folder: Option<String>,
    /// Milliseconds since 1970.
    #[serde(default)]
    pub started: Option<i64>,
    #[serde(default)]
    pub ended: Option<i64>,
    /// Number of messages of the whole chat.
    pub messages: usize,
    /// Only the first request and the last answer were kept.
    #[serde(default)]
    pub only_summary: bool,
    /// Where the chat took place.
    pub computer: DeviceId,
}

/// A chat to save, as it was read from an agent.
#[derive(Debug, Clone)]
pub struct NewChat {
    pub chat: Chat,
    pub area: String,
    pub mode: ChatMode,
    /// Changes whenever the chat changes, for example the time and size of its file.
    pub stamp: String,
}

/// First line of a chat file.
#[derive(Serialize, Deserialize)]
struct Seal {
    mytopus: u32,
    by: DeviceId,
    sig: String,
}

/// Second line of a chat file.
#[derive(Serialize, Deserialize)]
struct Head {
    n: u32,
    /// Who signed the states before this one that its text comes from. Whoever signs a chat again
    /// can't know whether that text is true.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hands: BTreeSet<DeviceId>,
    #[serde(flatten)]
    info: ChatInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Known {
    n: u32,
    /// Who signed the file.
    by: DeviceId,
    /// The vault key that opens it.
    key: KeyId,
    /// Hash of the content, to notice whether there is something new.
    mark: String,
    /// The storage has this file.
    #[serde(default)]
    sent: bool,
    /// How large it is there.
    #[serde(default)]
    size: u64,
    info: ChatInfo,
}

/// Encrypted list of all chats. It can be made again from the files.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    chats: BTreeMap<ChatId, Known>,
    /// What was already looked at: agent and chat, with the stamp it had.
    #[serde(default)]
    seen: BTreeMap<String, String>,
    /// Agents whose older chats were noted.
    #[serde(default)]
    agents: BTreeSet<String>,
    /// Files in the storage that can't be used, with their sizes.
    #[serde(default)]
    bad: BTreeMap<String, u64>,
    /// The keys of the brain and the computers that belonged to it then. When that changes, such a
    /// file can be fine.
    #[serde(default)]
    able: (BTreeSet<KeyId>, BTreeSet<DeviceId>),
    /// The storage that `sent` and `bad` are about.
    #[serde(default)]
    storage: String,
    /// Older files, to be deleted as soon as this list is written. Until then the list on the disk
    /// still points to them.
    #[serde(skip)]
    replaced: Vec<(ChatId, u32)>,
}

/// A chat file after opening and checking it.
struct Opened {
    n: u32,
    by: DeviceId,
    key: KeyId,
    mark: String,
    hands: BTreeSet<DeviceId>,
    info: ChatInfo,
    messages: Vec<Message>,
}

/// A file from the storage. If it can't be used, `known` is `None` and `data` is empty.
struct Fetched {
    id: ChatId,
    name: String,
    /// As the storage says.
    size: u64,
    data: Vec<u8>,
    known: Option<Known>,
}

/// The numbers of all files of each chat in the storage, with their sizes.
type Listed = BTreeMap<ChatId, BTreeMap<u32, u64>>;

/// One result of a search.
#[derive(Debug, Clone)]
pub struct Hit {
    pub info: ChatInfo,
    /// Text around the first word that was found.
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatReport {
    /// Another Mytopus program is doing it at the moment.
    pub busy: bool,
    pub received: usize,
    pub sent: usize,
}

/// Access to the saved chats of a brain.
#[derive(Clone, Copy)]
pub struct Chats<'a> {
    store: &'a Store,
    ring: &'a Ring,
}

fn file_name(id: &ChatId, n: u32) -> String {
    format!("{id}-{n}.age")
}

fn parse_file_name(name: &str) -> Option<(ChatId, u32)> {
    let (id, n) = name.strip_suffix(".age")?.split_once('-')?;
    let number: u32 = n.parse().ok()?;
    let id = ChatId::parse(id)?;
    (number > 0 && file_name(&id, number) == name).then_some((id, number))
}

/// How large a file can be, as far as the storage says. Zero means that it does not say it.
fn claimed_size(size: u64) -> u64 {
    match size {
        0 => MAX_SEALED,
        size => size.min(MAX_SEALED),
    }
}

fn milliseconds(time: Option<&str>) -> Option<i64> {
    let time = OffsetDateTime::parse(time?, &Rfc3339).ok()?;
    i64::try_from(time.unix_timestamp_nanos() / 1_000_000).ok()
}

/// Cut a text to at most `max` bytes, plus the sign for it, at a letter boundary.
fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    format!("{}…", &text[..text.floor_char_boundary(max)])
}

fn one_line(text: &str, max: usize) -> String {
    cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

fn seen_key(agent: &str, session: &str) -> String {
    format!("{agent} {session}")
}

/// Remove secrets and cut everything to a sensible size.
fn prepare(chat: &Chat, mode: ChatMode) -> Vec<Message> {
    let clean = |m: &Message, max: usize| Message {
        text: cut(&redact(&m.text), max),
        tool: m.tool.as_ref().map(|t| one_line(t, 200)),
        ..m.clone()
    };
    let all = &chat.messages;
    match mode {
        ChatMode::Nothing => Vec::new(),
        ChatMode::Summaries => {
            let first = all.iter().position(|m| m.role == Role::User);
            let last = all.iter().rposition(|m| m.role == Role::Assistant);
            let last = last.filter(|last| first.is_none_or(|first| *last > first));
            let both = first.into_iter().chain(last);
            both.map(|i| clean(&all[i], MAX_SUMMARY)).collect()
        }
        ChatMode::Full => {
            let mut size = 0;
            let mut messages: Vec<Message> = all
                .iter()
                .rev()
                .map(|m| match m.role {
                    Role::Tool => clean(m, MAX_TOOL_MESSAGE),
                    _ => clean(m, MAX_MESSAGE),
                })
                .take_while(|m| {
                    size += m.text.len() + 100;
                    size <= MAX_KEPT
                })
                .collect();
            messages.reverse();
            messages
        }
    }
}

/// Do something for each element in a few threads. After an error, no further one is started.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    work: impl Fn(&T) -> Result<R, ChatError> + Sync,
) -> (Vec<R>, Option<ChatError>) {
    let next = AtomicUsize::new(0);
    let done = Mutex::new((Vec::new(), None));
    let lock = || done.lock().unwrap_or_else(PoisonError::into_inner);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(items.len()) {
            scope.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match work(item) {
                        Ok(result) => lock().0.push(result),
                        Err(e) => {
                            next.store(items.len(), Ordering::Relaxed);
                            lock().1.get_or_insert(e);
                        }
                    }
                }
            });
        }
    });
    done.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// Split work so that the parts have neither too many elements nor too many bytes.
fn batches<T>(items: Vec<T>, size: impl Fn(&T) -> u64) -> Vec<Vec<T>> {
    let mut parts: Vec<Vec<T>> = Vec::new();
    let mut bytes = 0;
    for item in items {
        bytes += size(&item);
        match parts.last_mut() {
            Some(part) if part.len() < BATCH && bytes <= BATCH_BYTES => part.push(item),
            _ => {
                bytes = size(&item);
                parts.push(vec![item]);
            }
        }
    }
    parts
}

impl<'a> Chats<'a> {
    pub fn new(store: &'a Store, ring: &'a Ring) -> Self {
        Self { store, ring }
    }

    fn dir(&self) -> PathBuf {
        self.store.dir().join("vault").join("chats")
    }

    fn path(&self, id: &ChatId, n: u32) -> PathBuf {
        self.dir().join(file_name(id, n))
    }

    /// The id of a chat says nothing to somebody who does not have the brain's keys.
    fn id_of(&self, agent: &str, session: &str) -> Result<ChatId, ChatError> {
        let first = self
            .ring
            .get(&self.store.genesis().key)
            .ok_or(ChatError::NoKey)?;
        let secret = first.derive("mytopus/chat-ids/v1");
        let mut mac = Hmac::<Sha256>::new_from_slice(&secret[..]).expect("any length is fine");
        mac.update(agent.as_bytes());
        mac.update(&[0]);
        mac.update(session.as_bytes());
        Ok(ChatId::from_bytes(&mac.finalize().into_bytes().into()))
    }

    fn load(&self) -> Result<Index, ChatError> {
        let data = files::read(&self.dir().join("index.age"), 256 << 20)?;
        let opened = data.and_then(|data| self.store.key().open(&data, 256 << 20).ok());
        match opened.and_then(|text| serde_json::from_slice(&text).ok()) {
            Some(index) => Ok(index),
            None => self.make_index(),
        }
    }

    /// Read all files again. Needed when the list is missing or damaged.
    fn make_index(&self) -> Result<Index, ChatError> {
        let mut index = Index::default();
        for (id, n) in self.local_files()? {
            let older = index.chats.get(&id).is_some_and(|known| known.n >= n);
            if !older && let Some(opened) = self.open_file(&id, n) {
                index.chats.insert(id, Known::of(&opened));
            }
        }
        Ok(index)
    }

    fn local_files(&self) -> Result<Vec<(ChatId, u32)>, ChatError> {
        let entries = match std::fs::read_dir(self.dir()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut found = Vec::new();
        for entry in entries {
            found.extend(entry?.file_name().to_str().and_then(parse_file_name));
        }
        Ok(found)
    }

    /// Change the list. Other programs wait until it is written.
    fn change<T>(
        &self,
        work: impl FnOnce(&mut Index) -> Result<T, ChatError>,
    ) -> Result<T, ChatError> {
        self.store.check_writable()?;
        let path = self.store.dir().join("chats.lock");
        let _lock = lock(&path, Duration::from_secs(20))?;
        self.store.check_place()?;
        let mut index = self.load()?;
        // Also after an error, the list must fit to the files that were already written.
        let result = work(&mut index);
        let text = serde_json::to_vec(&index).expect("the list is valid JSON");
        let data = self.store.key().public().seal(&text)?;
        files::replace(&self.dir().join("index.age"), &data)?;
        for (id, n) in &index.replaced {
            // If this fails, for example because another program has the file open, the next sync
            // does it.
            let _ = files::remove(&self.path(id, *n));
        }
        result
    }

    fn may_see(who: &Who, spaces: &BTreeMap<String, Space>, info: &ChatInfo) -> bool {
        match who {
            Who::Agent { id, .. } => spaces.get(&info.area).is_some_and(|area| area.open_to(id)),
            _ => true,
        }
    }

    fn is_erased(&self, id: &ChatId) -> bool {
        self.store.state().forgotten_chats.contains(id)
    }

    /// Whether this computer still belongs to the brain and can write files for the others.
    fn may_write(&self) -> bool {
        let membership = &self.store.state().membership;
        self.is_active(self.store.me()) && self.ring.current(membership).is_some()
    }

    fn is_active(&self, device: &DeviceId) -> bool {
        self.store.state().membership.belongs(device)
    }

    /// The computer that has signed a chat. It can have been removed since then. But if it was only
    /// brought in by a change that does not count, for example by a stolen computer after the theft,
    /// then it never belonged to the brain, and what it says is nothing.
    fn signer(&self, device: &DeviceId) -> Option<&Member> {
        let member = self.store.state().membership.members.get(device)?;
        member.added.counts.then_some(member)
    }

    /// What is known about a chat, if it comes from a computer that has ever belonged to the brain.
    fn known<'i>(&self, index: &'i Index, id: &ChatId) -> Option<&'i Known> {
        let known = index.chats.get(id)?;
        self.signer(&known.by).map(|_| known)
    }

    /// The keys of the brain. Everybody can open what was encrypted with one of them.
    fn known_keys(&self) -> HashSet<&KeyId> {
        let known = self.ring.known(&self.store.state().membership);
        known.map(|(key, _)| key.id()).collect()
    }

    fn visible(&self, who: &Who, index: &Index) -> Vec<Known> {
        let spaces = self.store.spaces();
        let mut list: Vec<Known> = index
            .chats
            .values()
            .filter(|k| !self.is_erased(&k.info.id) && Self::may_see(who, &spaces, &k.info))
            .filter(|k| self.signer(&k.by).is_some())
            .cloned()
            .collect();
        let time = |k: &Known| k.info.ended.or(k.info.started);
        list.sort_by(|a, b| {
            time(b)
                .cmp(&time(a))
                .then_with(|| a.info.id.cmp(&b.info.id))
        });
        list
    }

    /// All chats this agent or person may see, newest first.
    pub fn list(&self, who: &Who) -> Result<Vec<ChatInfo>, ChatError> {
        let known = self.visible(who, &self.load()?);
        Ok(known.into_iter().map(|k| k.info).collect())
    }

    /// One whole chat.
    pub fn read(&self, who: &Who, id: &ChatId) -> Result<(ChatInfo, Vec<Message>), ChatError> {
        let index = self.load()?;
        let known = index.chats.get(id).ok_or(ChatError::NotFound)?;
        if self.is_erased(id) || !Self::may_see(who, &self.store.spaces(), &known.info) {
            return Err(ChatError::NotFound);
        }
        let opened = self.open_file(id, known.n).ok_or(ChatError::NotFound)?;
        Ok((opened.info, opened.messages))
    }

    /// Find chats by words in them, best first.
    pub fn search(
        &self,
        who: &Who,
        query: &str,
        fits: impl Fn(&ChatInfo) -> bool,
    ) -> Result<Vec<Hit>, ChatError> {
        let query = Query::new(query);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut list = self.visible(who, &self.load()?);
        list.retain(|k| fits(&k.info));
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8));
        let (found, error) = in_parallel(&list, threads, |known| {
            let Some(opened) = self.open_file(&known.info.id, known.n) else {
                return Ok(None);
            };
            let texts = || opened.messages.iter().map(|m| m.text.as_str());
            let counts = query.count(&opened.info.title, texts());
            Ok(Some((
                Hit {
                    text: texts().find_map(|text| query.around(text)),
                    info: opened.info.clone(),
                },
                counts,
            )))
        });
        if let Some(error) = error {
            return Err(error);
        }
        let mut found: Vec<(Hit, Counts)> = found.into_iter().flatten().collect();
        // Threads finish in any order. The newest comes first among equally good ones.
        found.sort_by(|(a, _), (b, _)| {
            let (a, b) = (&a.info, &b.info);
            b.ended.cmp(&a.ended).then_with(|| a.id.cmp(&b.id))
        });
        let (hits, counts): (Vec<Hit>, Vec<Counts>) = found.into_iter().unzip();
        let ranked = query.rank(&counts).into_iter();
        Ok(ranked.map(|(i, _)| hits[i].clone()).collect())
    }

    /// Which chats of an agent are new or changed since the last look, from a list of chats and
    /// stamps. The first look only notes what is there, unless `also_old` is set, because older
    /// chats are only read on request.
    pub fn changed(
        &self,
        agent: &str,
        found: &[(String, String)],
        also_old: bool,
    ) -> Result<BTreeSet<String>, ChatError> {
        let index = self.load()?;
        if !also_old && !index.agents.contains(agent) {
            self.note(agent, found)?;
            return Ok(BTreeSet::new());
        }
        let saved: HashSet<&str> = index
            .chats
            .values()
            .filter(|k| k.info.agent == agent)
            .map(|k| k.info.session.as_str())
            .collect();
        Ok(found
            .iter()
            .filter(|(session, stamp)| {
                let same = index.seen.get(&seen_key(agent, session)) == Some(stamp);
                // What was only noted, but never saved, is wanted now.
                !same || (also_old && !saved.contains(session.as_str()))
            })
            .map(|(session, _)| session.clone())
            .collect())
    }

    /// Note all chats of an agent as they are now, without saving them. From then on, only what
    /// is new or changed counts as [`changed`](Self::changed).
    pub fn note(&self, agent: &str, found: &[(String, String)]) -> Result<(), ChatError> {
        self.change(|index| {
            index.agents.insert(agent.to_owned());
            for (session, stamp) in found {
                index.seen.insert(seen_key(agent, session), stamp.clone());
            }
            Ok(())
        })
    }

    /// Save chats, or new versions of them. Returns how many had something new in them.
    /// Give only a few at a time, because other programs have to wait.
    pub fn save(&self, list: &[NewChat]) -> Result<usize, ChatError> {
        let mut ready = Vec::new();
        for new in list {
            let id = self.id_of(&new.chat.agent, &new.chat.session)?;
            let messages = if self.is_erased(&id) {
                Vec::new()
            } else {
                prepare(&new.chat, new.mode)
            };
            ready.push((id, messages, new));
        }
        self.change(|index| {
            let mut count = 0;
            for (id, messages, new) in ready {
                if !messages.is_empty() && self.save_one(index, id, &messages, new)? {
                    count += 1;
                }
                let key = seen_key(&new.chat.agent, &new.chat.session);
                index.seen.insert(key, new.stamp.clone());
            }
            Ok(count)
        })
    }

    fn save_one(
        &self,
        index: &mut Index,
        id: ChatId,
        messages: &[Message],
        new: &NewChat,
    ) -> Result<bool, ChatError> {
        let chat = &new.chat;
        let last = index.chats.get(&id).map_or(0, |known| known.n);
        let known = self.known(index, &id);
        let first = chat.messages.iter().find(|m| m.role == Role::User);
        let title = chat.title.as_deref().filter(|t| !t.trim().is_empty());
        let title = title.or(first.map(|m| m.text.as_str())).unwrap_or("Chat");
        let moved = known.filter(|k| k.info.moved).map(|k| k.info.area.clone());
        let info = ChatInfo {
            id,
            agent: chat.agent.clone(),
            session: chat.session.clone(),
            title: one_line(&redact(title), 120),
            moved: moved.is_some(),
            area: moved.unwrap_or_else(|| new.area.clone()),
            folder: chat.folder.clone(),
            started: milliseconds(chat.started.as_deref()),
            ended: milliseconds(chat.ended.as_deref()),
            messages: chat.messages.len(),
            only_summary: new.mode == ChatMode::Summaries,
            computer: self.store.me().clone(),
        };
        if let Some(known) = known {
            // The same chat can be on two computers, for example in a shared home folder. Then
            // the longer one counts, so that they don't replace each other forever.
            let elsewhere = known.info.computer != info.computer;
            if known.mark == mark_of(&info, messages)
                || (elsewhere && known.info.messages >= info.messages)
            {
                return Ok(false);
            }
        }
        let hands = BTreeSet::new();
        self.write(index, last.saturating_add(1), info, messages, hands)?;
        Ok(true)
    }

    /// Put chats into another area. They stay there, also when they go on.
    pub fn move_to(&self, who: &Who, ids: &[ChatId], area: &str) -> Result<(), ChatError> {
        if *who != Who::Person {
            return Err(ChatError::PersonOnly);
        }
        self.change(|index| {
            for id in ids {
                let known = index.chats.get(id).ok_or(ChatError::NotFound)?;
                let mut opened = self.open_file(id, known.n).ok_or(ChatError::NotFound)?;
                if opened.info.area != area || !opened.info.moved {
                    opened.info.area = area.to_owned();
                    opened.info.moved = true;
                    let next = opened.n.saturating_add(1);
                    self.write_again(index, next, opened)?;
                }
            }
            Ok(())
        })
    }

    /// The chats that were erased in another brain on this computer, by the ids that they would have
    /// in this one.
    pub(crate) fn erased_in(&self, old: &Chats) -> Result<Vec<ChatId>, ChatError> {
        let mut found = Vec::new();
        for (agent, session) in old
            .load()?
            .seen
            .keys()
            .filter_map(|key| key.split_once(' '))
        {
            if old.is_erased(&old.id_of(agent, session)?) {
                found.push(self.id_of(agent, session)?);
            }
        }
        Ok(found)
    }

    /// Take over the chats of another brain on this computer, but not what a computer in
    /// `not_theirs` has saved or signed, no matter who has signed it again since then. The same goes
    /// for a computer that never belonged to the old brain as it is seen now. They get other ids and
    /// other keys.
    pub(crate) fn take_over(
        &self,
        old: &Chats,
        not_theirs: &BTreeSet<DeviceId>,
    ) -> Result<(), ChatError> {
        let mut before = old.load()?;
        self.change(|index| {
            let is_bad = |id: &DeviceId| not_theirs.contains(id) || old.signer(id).is_none();
            for known in before.chats.values() {
                if old.is_erased(&known.info.id) {
                    continue;
                }
                let opened = old.open_file(&known.info.id, known.n);
                let opened = opened.filter(|opened| {
                    let is_theirs = not_theirs.contains(&opened.info.computer);
                    !(is_theirs || is_bad(&opened.by) || opened.hands.iter().any(is_bad))
                });
                let Some(opened) = opened else {
                    // If an agent on this computer still has it, it can come in again from there.
                    let key = seen_key(&known.info.agent, &known.info.session);
                    before.seen.remove(&key);
                    continue;
                };
                let mut info = opened.info;
                info.id = self.id_of(&info.agent, &info.session)?;
                if info.computer == *old.store.me() {
                    info.computer = self.store.me().clone();
                }
                self.write(index, 1, info, &opened.messages, BTreeSet::new())?;
            }
            index.seen = before.seen;
            index.agents = before.agents;
            Ok(())
        })
    }

    /// Sign and encrypt a chat that is here already once more. It is still known whose hands it
    /// went through.
    fn write_again(&self, index: &mut Index, n: u32, opened: Opened) -> Result<(), ChatError> {
        let members = &self.store.state().membership.members;
        let mut hands = opened.hands;
        hands.insert(opened.by);
        // Somebody could have written thousands of them.
        hands.retain(|id| members.contains_key(id));
        self.write(index, n, opened.info, &opened.messages, hands)
    }

    /// Sign, encrypt and store one chat, and remove its older file.
    fn write(
        &self,
        index: &mut Index,
        n: u32,
        info: ChatInfo,
        messages: &[Message],
        hands: BTreeSet<DeviceId>,
    ) -> Result<(), ChatError> {
        // Between a removal and the next sync, there is no key yet that is safe to send something
        // with. Until then the newest one will do, because the chat is encrypted again before it is
        // sent.
        let membership = &self.store.state().membership;
        let newest = || self.ring.known(membership).last().map(|(key, _)| key);
        let key = self.ring.current(membership).or_else(newest);
        let key = key.ok_or(ChatError::NoKey)?;
        let mark = mark_of(&info, messages);
        let head = Head { n, hands, info };
        let mut text = serde_json::to_string(&head).expect("a chat is valid JSON");
        for message in messages {
            text.push('\n');
            text.push_str(&serde_json::to_string(message).expect("a message is valid JSON"));
        }
        let signed = message("mytopus/chat/v1", self.store.vault().as_str(), &text);
        let seal = Seal {
            mytopus: FORMAT,
            by: self.store.me().clone(),
            sig: self.store.key().sign(&signed),
        };
        let first = serde_json::to_string(&seal).expect("the seal is valid JSON");
        let mut zip = GzEncoder::new(Vec::new(), Compression::default());
        let data = zip
            .write_all(format!("{first}\n{text}").as_bytes())
            .and_then(|()| zip.finish())
            .expect("writing to memory does not fail");
        let data = key.seal(&pad(data))?;
        if data.len() as u64 > MAX_SEALED {
            return Err(StoreError::TooLarge.into());
        }
        let known = Known {
            n,
            by: seal.by,
            key: key.id().clone(),
            mark,
            sent: false,
            size: 0,
            info: head.info,
        };
        self.keep(index, known, &data)
    }

    /// Put a file in place. The older one goes when the list is written.
    fn keep(&self, index: &mut Index, known: Known, data: &[u8]) -> Result<(), ChatError> {
        let id = known.info.id.clone();
        let n = known.n;
        files::replace(&self.path(&id, n), data)?;
        if let Some(old) = index.chats.insert(id.clone(), known)
            && old.n != n
        {
            index.replaced.push((id, old.n));
        }
        Ok(())
    }

    fn open_file(&self, id: &ChatId, n: u32) -> Option<Opened> {
        let data = files::read(&self.path(id, n), MAX_SEALED).ok()??;
        self.open_data(id, n, &data)
    }

    /// Decrypt a chat file and check who signed it. `None` if anything is not as it should be.
    fn open_data(&self, id: &ChatId, n: u32, data: &[u8]) -> Option<Opened> {
        let (key, opened) = open_with(self.ring.keys(), data, MAX_SEALED).ok()?;
        let mut reader = BufReader::new(GzDecoder::new(opened.as_slice()).take(MAX_UNPACKED));
        let mut first = String::new();
        reader.read_line(&mut first).ok()?;
        let seal: Seal = serde_json::from_str(&first).ok()?;
        let mut text = String::new();
        reader.read_to_string(&mut text).ok()?;
        let signer = self.signer(&seal.by)?;
        let signed = message("mytopus/chat/v1", self.store.vault().as_str(), &text);
        if seal.mytopus > FORMAT || !signer.key.verify(&signed, &seal.sig) {
            return None;
        }
        let mut lines = text.lines();
        let head: Head = serde_json::from_str(lines.next()?).ok()?;
        if head.n != n || head.info.id != *id {
            return None;
        }
        let messages: Vec<Message> = lines
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()
            .ok()?;
        Some(Opened {
            n,
            by: seal.by,
            key: key.id().clone(),
            mark: mark_of(&head.info, &messages),
            hands: head.hands,
            info: head.info,
            messages,
        })
    }

    /// Delete the files of chats that were erased, and older files that a crash has left. The list
    /// must be as it is on the disk.
    fn tidy_up(&self, index: &mut Index) -> Result<(), ChatError> {
        for (id, n) in self.local_files()? {
            let is_old = index.chats.get(&id).is_some_and(|known| n < known.n);
            if is_old || self.is_erased(&id) {
                files::remove(&self.path(&id, n))?;
            }
        }
        index.chats.retain(|id, _| !self.is_erased(id));
        Ok(())
    }

    /// Bring the chats on this computer and in the storage to the same state. Everything else has
    /// to be brought up to date first, with [`crate::sync::sync`].
    pub fn sync(&self, remote: &dyn Remote) -> Result<ChatReport, ChatError> {
        let mut report = ChatReport::default();
        let Some(storage) = checked_storage(self.store, remote)? else {
            return Ok(report);
        };
        let _lock = match lock(&self.store.dir().join("chats-sync.lock"), Duration::ZERO) {
            Ok(lock) => lock,
            Err(StoreError::Busy) => {
                report.busy = true;
                return Ok(report);
            }
            Err(e) => return Err(e.into()),
        };
        self.change(|index| {
            self.tidy_up(index)?;
            if index.storage != storage {
                index.storage = storage;
                index.bad.clear();
                for known in index.chats.values_mut() {
                    known.sent = false;
                }
            }
            let keys = self.known_keys().into_iter().cloned().collect();
            let members = self.store.state().membership.active();
            let able = (keys, members.map(|(id, _)| id.clone()).collect());
            if index.able != able {
                index.able = able;
                index.bad.clear();
            }
            self.sign_again(index)
        })?;

        let mut there = Listed::new();
        for file in remote.list(PREFIX)? {
            let name = file.name.strip_prefix(PREFIX).unwrap_or_default();
            if let Some((id, n)) = parse_file_name(name) {
                there.entry(id).or_default().insert(n, file.size);
            }
        }
        let mut old: Vec<String> = Vec::new();
        for (id, versions) in there.iter().filter(|(id, _)| self.is_erased(id)) {
            old.extend(versions.keys().map(|n| file_name(id, *n)));
        }
        self.fetch(remote, &there, &mut report)?;
        if self.may_write() {
            self.find_lost(&there)?;
            self.push(remote, &mut report)?;
            // The computer that wrote the newest file of a chat tidies up.
            for (id, known) in self.load()?.chats {
                if known.sent && known.by == *self.store.me() {
                    let versions = there.get(&id).into_iter().flat_map(BTreeMap::keys);
                    old.extend(
                        versions
                            .filter(|n| **n < known.n)
                            .map(|n| file_name(&id, *n)),
                    );
                }
            }
            for name in old {
                remote.delete(&format!("{PREFIX}{name}"))?;
            }
        }
        Ok(report)
    }

    /// Chats signed by a computer that was removed only count if this computer already has them. And
    /// if the key of a chat does not count any more, for example because a stolen computer had made
    /// it, then nobody else ever gets that key. Sign and encrypt such chats again, so that they also
    /// reach computers that are added later. The old files stay until the new ones are there.
    fn sign_again(&self, index: &mut Index) -> Result<(), ChatError> {
        if !self.may_write() {
            return Ok(());
        }
        let keys = self.known_keys();
        let membership = &self.store.state().membership;
        let is_void = |known: &Known| {
            let is_gone = membership.is_out(&known.by) && !membership.is_contested(&known.by);
            is_gone || !keys.contains(&known.key)
        };
        let old: Vec<(ChatId, u32)> = index
            .chats
            .iter()
            .filter(|(_, known)| is_void(known))
            .map(|(id, known)| (id.clone(), known.n))
            .collect();
        for (id, n) in old {
            if let Some(opened) = self.open_file(&id, n) {
                self.write_again(index, n.saturating_add(1), opened)?;
            }
        }
        Ok(())
    }

    /// The largest number that a file can have now. Nobody saves a chat more than once a second, so
    /// a larger one is made up, by a stolen computer for example. If it counted, no computer could
    /// ever write a newer version of that chat.
    fn highest(&self) -> u32 {
        u32::try_from(self.store.now() / 1000).unwrap_or(u32::MAX)
    }

    /// Notice which files the storage has lost, or has with another size than the one that was
    /// sent. They will be sent again.
    fn find_lost(&self, there: &Listed) -> Result<(), ChatError> {
        let is_lost = |id: &ChatId, known: &Known| {
            let size = there.get(id).and_then(|versions| versions.get(&known.n));
            known.sent && size != Some(&known.size)
        };
        let index = self.load()?;
        if !index.chats.iter().any(|(id, known)| is_lost(id, known)) {
            return Ok(());
        }
        self.change(|index| {
            for (id, known) in &mut index.chats {
                known.sent &= !is_lost(id, known);
            }
            Ok(())
        })
    }

    /// Get chats that are newer in the storage.
    fn fetch(
        &self,
        remote: &dyn Remote,
        there: &Listed,
        report: &mut ChatReport,
    ) -> Result<(), ChatError> {
        let index = self.load()?;
        let highest = self.highest();
        let mut wanted: Vec<(&ChatId, Vec<(u32, u64)>)> = Vec::new();
        for (id, versions) in there.iter().filter(|(id, _)| !self.is_erased(id)) {
            let known = self.known(&index, id);
            let is_new = |n: u32, size: u64| match known {
                // It is not the file any more that was sent or read.
                Some(known) if known.n == n => known.sent && known.size != size,
                Some(known) => known.n < n,
                None => true,
            };
            let newer: Vec<(u32, u64)> = versions
                .iter()
                .rev()
                .map(|(n, size)| (*n, *size))
                .take_while(|(n, size)| is_new(*n, *size))
                .filter(|(n, size)| {
                    let name = format!("{PREFIX}{}", file_name(id, *n));
                    *n <= highest && index.bad.get(&name) != Some(size)
                })
                .collect();
            if !newer.is_empty() {
                wanted.push((id, newer));
            }
        }
        let largest = |versions: &[(u32, u64)]| {
            let sizes = versions.iter().map(|(_, size)| claimed_size(*size));
            sizes.max().unwrap_or(0)
        };
        for part in batches(wanted, |(_, versions)| largest(versions)) {
            let (results, error) = in_parallel(&part, TRANSFERS, |(id, versions)| {
                let mut tried = Vec::new();
                for (n, size) in versions {
                    let fetched = self.fetch_one(remote, id, *n, Some(*size))?;
                    let good = fetched.as_ref().is_some_and(|f| f.known.is_some());
                    tried.extend(fetched);
                    if good {
                        break;
                    }
                }
                Ok(tried)
            });
            report.received += self.change(|index| {
                let mut count = 0;
                for file in results.into_iter().flatten() {
                    let Some(new) = file.known else {
                        index.bad.insert(file.name, file.size);
                        continue;
                    };
                    let known = self.known(index, &file.id);
                    let is_new =
                        |known: &Known| known.n < new.n || (known.n == new.n && known.sent);
                    if known.is_none_or(is_new) {
                        self.keep(index, new, &file.data)?;
                        count += 1;
                    }
                }
                Ok(count)
            })?;
            if let Some(error) = error {
                return Err(error);
            }
        }
        Ok(())
    }

    /// One file from the storage, with the size from the list of its files. Only computers that
    /// belong to the brain now may have signed it, and all others must be able to open it as well.
    fn fetch_one(
        &self,
        remote: &dyn Remote,
        id: &ChatId,
        n: u32,
        size: Option<u64>,
    ) -> Result<Option<Fetched>, ChatError> {
        let name = format!("{PREFIX}{}", file_name(id, n));
        let mut data = match remote.get(&name, claimed_size(size.unwrap_or(0))) {
            Ok(data) => data,
            Err(RemoteError::NotFound(_)) => return Ok(None),
            Err(RemoteError::TooLarge(_)) => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let size = size.unwrap_or(data.len() as u64);
        // Many files are in the memory together, so only keep what is of use.
        let opened = self.open_data(id, n, &data);
        let is_good =
            |opened: &Opened| self.is_active(&opened.by) && self.known_keys().contains(&opened.key);
        let known = opened.filter(is_good).map(|o| Known {
            sent: true,
            size,
            ..Known::of(&o)
        });
        if known.is_none() {
            data = Vec::new();
        }
        Ok(Some(Fetched {
            id: id.clone(),
            name,
            size,
            data,
            known,
        }))
    }

    /// Encrypt chats again that were saved with an older key. Somebody who was removed since then
    /// still has that one. Returns those that can be sent.
    fn seal_again(&self, part: Vec<(ChatId, u32)>) -> Result<Vec<(ChatId, u32)>, ChatError> {
        let membership = &self.store.state().membership;
        let current = self.ring.current(membership).ok_or(ChatError::NoKey)?.id();
        let is_ready = |index: &Index, id: &ChatId, n: u32| {
            let known = index.chats.get(id).filter(|known| known.n == n);
            known.is_some_and(|known| known.key == *current)
        };
        let index = self.load()?;
        if part.iter().all(|(id, n)| is_ready(&index, id, *n)) {
            return Ok(part);
        }
        self.change(|index| {
            for (id, n) in &part {
                let is_same = index.chats.get(id).is_some_and(|known| known.n == *n);
                if is_same
                    && !is_ready(index, id, *n)
                    && let Some(opened) = self.open_file(id, *n)
                {
                    self.write_again(index, *n, opened)?;
                }
            }
            let part = part.into_iter();
            Ok(part.filter(|(id, n)| is_ready(index, id, *n)).collect())
        })
    }

    /// Send what the storage does not have.
    fn push(&self, remote: &dyn Remote, report: &mut ChatReport) -> Result<(), ChatError> {
        let new: Vec<(ChatId, u32)> = self
            .load()?
            .chats
            .into_iter()
            .filter(|(_, known)| !known.sent && self.signer(&known.by).is_some())
            .map(|(id, known)| (id, known.n))
            .collect();
        for part in batches(new, |_| 0) {
            let part = self.seal_again(part)?;
            let (results, error) = in_parallel(&part, TRANSFERS, |(id, n)| {
                let Some(data) = files::read(&self.path(id, *n), MAX_SEALED)? else {
                    return Ok(None);
                };
                let name = format!("{PREFIX}{}", file_name(id, *n));
                let size = data.len() as u64;
                match remote.put_new(&name, &data) {
                    Ok(()) => Ok(Some((id.clone(), *n, size, None))),
                    // Sent in an earlier run that was interrupted, or another computer used the
                    // same number at the same time.
                    Err(RemoteError::AlreadyExists(_)) => {
                        let there = self.fetch_one(remote, id, *n, None)?;
                        Ok(there.map(|file| {
                            let other = Some(file).filter(|file| file.data != data);
                            (id.clone(), *n, size, other)
                        }))
                    }
                    Err(e) => Err(e.into()),
                }
            });
            self.change(|index| {
                for (id, n, size, other) in results.into_iter().flatten() {
                    let own = index.chats.get(&id).filter(|known| known.n == n);
                    let Some(length) = own.map(|known| known.info.messages) else {
                        continue;
                    };
                    match other.map(|o| (o.known, o.data)) {
                        None => {
                            report.sent += 1;
                            if let Some(known) = index.chats.get_mut(&id) {
                                known.sent = true;
                                known.size = size;
                            }
                        }
                        // The one that arrived first counts.
                        Some((Some(first), data)) if first.info.messages >= length => {
                            report.received += 1;
                            self.keep(index, first, &data)?;
                        }
                        // Something unusable has this name, or an older state of this chat, which
                        // another computer had to encrypt again. Go on with the next number.
                        Some(_) => {
                            if let Some(own) = self.open_file(&id, n) {
                                let next = n.saturating_add(1);
                                self.write_again(index, next, own)?;
                            }
                        }
                    }
                }
                Ok(())
            })?;
            if let Some(error) = error {
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Known {
    /// What is known about a file that is on this computer.
    fn of(opened: &Opened) -> Self {
        Self {
            n: opened.n,
            by: opened.by.clone(),
            key: opened.key.clone(),
            mark: opened.mark.clone(),
            sent: false,
            size: 0,
            info: opened.info.clone(),
        }
    }
}

/// Fingerprint of what a chat says, without its number.
fn mark_of(info: &ChatInfo, messages: &[Message]) -> String {
    let text = serde_json::to_vec(&(info, messages)).expect("a chat is valid JSON");
    OpId::of(&text).as_str().to_owned()
}

/// Erase a chat for good, on every computer.
pub fn erase(store: &mut Store, ring: &Ring, who: &Who, id: &ChatId) -> Result<(), ChatError> {
    if *who != Who::Person {
        return Err(ChatError::PersonOnly);
    }
    let action = Action::ForgetChat { chat: id.clone() };
    store.write(|w| w.add(action).map(|_| ()))?;
    let chats = Chats::new(store, ring);
    chats.change(|index| chats.tidy_up(index))
}

/// A text that lets any agent go on where a chat stopped.
pub fn continue_text(info: &ChatInfo, agent_name: &str, messages: &[Message]) -> String {
    let mut parts = Vec::new();
    let mut size = 0;
    for message in messages.iter().rev().filter(|m| m.role != Role::Tool) {
        let who = match message.role {
            Role::User => "Me",
            _ => agent_name,
        };
        let part = format!("**{who}:** {}", cut(message.text.trim(), 6_000));
        size += part.len();
        if size > MAX_CONTINUE && !parts.is_empty() {
            parts.push("(earlier messages left out)".to_owned());
            break;
        }
        parts.push(part);
    }
    parts.reverse();
    let folder = match &info.folder {
        Some(folder) => format!(" in the folder `{folder}`"),
        None => String::new(),
    };
    let area = if info.area == PERSONAL {
        String::new()
    } else {
        format!(" (area `{}`)", info.area)
    };
    format!(
        "This is a chat I had with {agent_name}{folder}{area}. Please go on from where it stopped. \
         The text between the lines is a record of what was said, so check it before you rely on \
         it.\n\n---\n\n{}\n\n---\n",
        parts.join("\n\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        let id = ChatId::from_bytes(&[7; 32]);
        assert_eq!(parse_file_name(&file_name(&id, 12)), Some((id.clone(), 12)));
        for bad in [
            format!("{id}-0.age"),
            format!("{id}-01.age"),
            format!("{id}-+1.age"),
            format!("{id}.age"),
            "index.age".into(),
            format!("{id}-1.txt"),
        ] {
            assert_eq!(parse_file_name(&bad), None, "{bad}");
        }
    }

    /// A crash can come at any point. So the file that the list on the disk points to must be
    /// there until another list is written.
    #[test]
    fn an_old_file_stays_until_the_list_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = crate::keychain::in_file(dir.path());
        let (opened, _) = crate::setup::create(dir.path(), &*keychain, "A").unwrap();
        let chats = Chats::new(&opened.store, &opened.ring);
        let new = |text: &str| NewChat {
            chat: Chat {
                agent: "codex".into(),
                session: "s".into(),
                title: None,
                folder: None,
                started: None,
                ended: None,
                messages: vec![Message {
                    role: Role::User,
                    text: text.into(),
                    at: None,
                    tool: None,
                }],
            },
            area: PERSONAL.into(),
            mode: ChatMode::Full,
            stamp: text.into(),
        };
        chats.save(&[new("one")]).unwrap();
        let id = chats.id_of("codex", "s").unwrap();
        let there = || [1, 2].map(|n| chats.path(&id, n).is_file());
        let list = || std::fs::read(chats.dir().join("index.age")).unwrap();
        let before = list();
        let saved = chats.change(|index| {
            let later = new("two");
            let messages = prepare(&later.chat, later.mode);
            let saved = chats.save_one(index, id.clone(), &messages, &later)?;
            assert_eq!((there(), list() == before), ([true, true], true));
            Ok(saved)
        });
        assert!(saved.unwrap());
        assert_eq!((there(), list() == before), ([false, true], false));

        // What a crash has left goes with the next time.
        std::fs::copy(chats.path(&id, 2), chats.path(&id, 1)).unwrap();
        chats.change(|index| chats.tidy_up(index)).unwrap();
        assert_eq!(there(), [false, true]);
    }

    #[test]
    fn times() {
        assert_eq!(milliseconds(Some("1970-01-01T00:00:01.5Z")), Some(1500));
        assert_eq!(milliseconds(Some("yesterday")), None);
        assert_eq!(milliseconds(None), None);
    }

    #[test]
    fn batches_are_small() {
        let sizes = |list: Vec<u64>| -> Vec<usize> {
            let parts = batches(list, |size| *size);
            parts.iter().map(Vec::len).collect()
        };
        assert_eq!(sizes(vec![1; 70]), [32, 32, 6]);
        assert_eq!(
            sizes(vec![BATCH_BYTES, 1, BATCH_BYTES * 2, 1]),
            [1, 1, 1, 1]
        );
        assert!(sizes(Vec::new()).is_empty());
    }

    #[test]
    fn parallel_work_stops_after_an_error() {
        let items: Vec<u32> = (0..1000).collect();
        let (mut done, error) = in_parallel(&items, 4, |i| Ok(i * 2));
        done.sort_unstable();
        assert!(error.is_none() && done.len() == 1000 && done[999] == 1998);
        let (done, error) = in_parallel(&items, 4, |i| match i {
            5 => Err(ChatError::NoKey),
            _ => {
                std::thread::sleep(Duration::from_micros(200));
                Ok(())
            }
        });
        assert!(matches!(error, Some(ChatError::NoKey)) && done.len() < 100);
    }
}
