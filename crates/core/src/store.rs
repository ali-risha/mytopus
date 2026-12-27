//! The brain's data on this computer: signed changes and their contents, shared safely by all
//! Mytopus programs that run at the same time.
//!
//! Changes are only ever added at the end of a file, one file for each device and recovery kit.
//! Whoever writes holds the lock. Reading needs no lock.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::blobs::{Blob, Blobs, read_new_lines};
use crate::body::Body;
use crate::files;
use crate::graph::{Ends, Graph, MAX_ENDS, Set, Waiting, ends_of, left_by_all};
use crate::ids::{DeviceId, Digest, OpId, VaultId, hex, random_bytes};
use crate::intake::take_in;
use crate::keys::SecretKey;
use crate::membership::{Event, Membership, View};
use crate::op::{Action, Genesis, Heads, MAX_PAYLOAD, MAX_TIME, OpError, Signed, SignedGenesis};
use crate::state::{Contents, Entry, Logs, State, Trust};

const LOCK_WAIT: Duration = Duration::from_secs(20);
/// The file with [`Store::local_id`].
const LOCAL_ID: &str = "local-id";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("There is no brain on this computer yet.")]
    Missing,
    #[error("There is already a brain on this computer.")]
    Exists,
    #[error("A file of the brain is damaged: {0}")]
    Damaged(PathBuf),
    #[error("Another Mytopus program is busy. Please try again in a moment.")]
    Busy,
    #[error("This computer was removed from the brain.")]
    Removed,
    #[error("The brain was changed by a newer Mytopus. Please update Mytopus on this computer.")]
    Newer,
    #[error("The key of this computer does not fit this brain.")]
    WrongKey,
    #[error("This is too large to be stored.")]
    TooLarge,
    #[error("There are more changes in this brain than Mytopus can work with.")]
    TooMuch,
    #[error("This brain can only be read here.")]
    ReadOnly,
    #[error("Another brain has taken the place of this one.")]
    Replaced,
}

trait At<T> {
    fn at(self, path: &Path) -> Result<T, StoreError>;
}

impl<T> At<T> for io::Result<T> {
    fn at(self, path: &Path) -> Result<T, StoreError> {
        self.map_err(|source| StoreError::Io {
            path: path.to_owned(),
            source,
        })
    }
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    let ms = time.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(MAX_TIME));
    ms.min(MAX_TIME)
}

/// Held while writing. Other programs wait until it is dropped.
#[must_use]
pub struct Lock(#[allow(dead_code)] File);

/// Take a lock file, waiting for other programs for a limited time.
pub fn lock(path: &Path, wait: Duration) -> Result<Lock, StoreError> {
    if let Some(dir) = path.parent() {
        files::private_dir(dir).at(dir)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .at(path)?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Lock(file)),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(TryLockError::WouldBlock) => return Err(StoreError::Busy),
            Err(TryLockError::Error(e)) => return Err(e).at(path),
        }
    }
}

/// Changes and contents that came from the storage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Incoming {
    pub ops: Vec<Signed>,
    pub blobs: HashMap<Digest, Blob>,
}

/// What became of them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ingested {
    /// New changes that were taken in.
    pub added: usize,
    /// Changes that need others which have not arrived yet, and contents that may belong to them.
    pub left: Incoming,
    /// Devices and recovery kits whose changes have not arrived completely.
    pub missing: BTreeSet<DeviceId>,
    /// Changes that were thrown away, because they can't be right or have a wrong signature.
    pub refused: usize,
    /// Only a newer Mytopus understands some of the changes that are left, and their author belongs
    /// to the brain.
    pub newer: bool,
    /// This device has signed some of the new changes itself, but did not know them any more. So its
    /// files were copied or restored, and perhaps somebody else goes on with its key.
    pub copied: bool,
}

/// What somebody did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Deeds {
    /// What they did to the members, the first one in front.
    pub members: Vec<Deed>,
    /// How often they saved, deleted, erased or approved something.
    pub others: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deed {
    pub event: Event,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Added(DeviceId),
    NewKit(DeviceId),
    Removed(DeviceId),
}

/// The brain's data on this computer.
pub struct Store {
    dir: PathBuf,
    local_id: Option<String>,
    vault: VaultId,
    signed_genesis: SignedGenesis,
    genesis: Genesis,
    key: SecretKey,
    me: DeviceId,
    logs: Logs,
    /// The same changes as signed text, for sending them.
    signed: BTreeMap<DeviceId, Vec<Signed>>,
    graph: Graph,
    /// Changes from the files that name others which are not there. Another program may still be
    /// writing them.
    waiting: Vec<(Signed, Entry)>,
    /// How many bytes of each file were read.
    read: BTreeMap<DeviceId, u64>,
    /// Set if this shows the brain as if something had not happened.
    view: Option<View>,
    blobs: Blobs,
    trust: Trust,
    state: State,
    clock: fn() -> i64,
}

impl Store {
    fn vault_dir(dir: &Path) -> PathBuf {
        dir.join("vault")
    }

    pub fn exists(dir: &Path) -> bool {
        Self::vault_dir(dir).join("genesis.json").is_file()
    }

    /// A random name of the brain in this folder. Another one has another name, also if it is the
    /// same brain, set up here once more.
    pub fn local_id(dir: &Path) -> Result<Option<String>, StoreError> {
        let path = Self::vault_dir(dir).join(LOCAL_ID);
        let data = files::read(&path, 100).at(&path)?;
        Ok(data.and_then(|data| String::from_utf8(data).ok()))
    }

    /// Fails if another brain has taken the place of this one in the meantime. Nothing of this one
    /// may get into that.
    pub fn check_place(&self) -> Result<(), StoreError> {
        match Self::exists(&self.dir) && Self::local_id(&self.dir)? == self.local_id {
            true => Ok(()),
            false => Err(StoreError::Replaced),
        }
    }

    /// Start with a new brain, or with the first record of one that another device made.
    pub fn create(dir: &Path, key: SecretKey, genesis: &SignedGenesis) -> Result<Self, StoreError> {
        let _lock = lock(&dir.join("lock"), LOCK_WAIT)?;
        if Self::exists(dir) {
            return Err(StoreError::Exists);
        }
        genesis.read().map_err(|_| StoreError::WrongKey)?;
        let vault = Self::vault_dir(dir);
        let ops = vault.join("ops");
        files::private_dir(&ops).at(&ops)?;
        let path = vault.join(LOCAL_ID);
        files::replace(&path, hex(&random_bytes::<16>()).as_bytes()).at(&path)?;
        let path = vault.join("genesis.json");
        let text = serde_json::to_vec(genesis).expect("the first record can be written as JSON");
        files::replace(&path, &text).at(&path)?;
        Self::open(dir, key)
    }

    pub fn open(dir: &Path, key: SecretKey) -> Result<Self, StoreError> {
        let vault_dir = Self::vault_dir(dir);
        // First, so that it is never the one of a brain that comes while this one is read.
        let local_id = Self::local_id(dir)?;
        let path = vault_dir.join("genesis.json");
        let text = files::read(&path, 1 << 20)
            .at(&path)?
            .ok_or(StoreError::Missing)?;
        let signed_genesis: SignedGenesis =
            serde_json::from_slice(&text).map_err(|_| StoreError::Damaged(path.clone()))?;
        let genesis = signed_genesis.read().map_err(|e| match e {
            OpError::Newer => StoreError::Newer,
            _ => StoreError::Damaged(path),
        })?;
        let blob_dir = vault_dir.join("blobs");
        let blobs = Blobs::open(&blob_dir).at(&blob_dir)?;
        let trust = Trust::default();
        let mut store = Self {
            dir: dir.to_owned(),
            local_id,
            vault: signed_genesis.id(),
            me: key.public().id(),
            state: State::compute(&genesis, &Logs::new(), &trust),
            graph: Graph::new(&genesis),
            signed_genesis,
            genesis,
            key,
            logs: Logs::new(),
            signed: BTreeMap::new(),
            waiting: Vec::new(),
            read: BTreeMap::new(),
            view: None,
            blobs,
            trust,
            clock: now_ms,
        };
        store.refresh()?;
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn vault(&self) -> &VaultId {
        &self.vault
    }

    pub fn genesis(&self) -> &Genesis {
        &self.genesis
    }

    pub fn signed_genesis(&self) -> &SignedGenesis {
        &self.signed_genesis
    }

    /// This device.
    pub fn me(&self) -> &DeviceId {
        &self.me
    }

    pub fn key(&self) -> &SecretKey {
        &self.key
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn blobs(&self) -> &Blobs {
        &self.blobs
    }

    /// Signed changes of one device or recovery kit without the first ones. They are in the order in
    /// which they came in here.
    pub fn signed_after(&self, signer: &DeviceId, after: u64) -> &[Signed] {
        let all = self.signed.get(signer).map_or(&[][..], Vec::as_slice);
        let skip = usize::try_from(after).unwrap_or(usize::MAX).min(all.len());
        &all[skip..]
    }

    /// How many changes of each device and recovery kit are here.
    pub fn heights(&self) -> BTreeMap<DeviceId, u64> {
        let logs = self.logs.iter();
        logs.map(|(signer, log)| (signer.clone(), log.len() as u64))
            .collect()
    }

    /// The last changes of each device and recovery kit that are here.
    pub fn heads(&self) -> BTreeMap<DeviceId, Heads> {
        self.graph.ends().heads()
    }

    /// Changes from which it follows that everything else is here, too.
    pub(crate) fn newest(&self) -> BTreeMap<DeviceId, Heads> {
        self.graph.ends().tips()
    }

    /// Whether these changes are here, and so everything that their authors had seen.
    pub fn has(&self, heads: &BTreeMap<DeviceId, Heads>) -> bool {
        let is_here = |signer: &DeviceId, id: &OpId| {
            let found = self.graph.find(id);
            found.is_some_and(|(by, _)| by == signer)
        };
        let mut heads = heads.iter();
        heads.all(|(signer, heads)| heads.iter().all(|id| is_here(signer, id)))
    }

    /// The last changes of somebody up to a time, by their own clock. Whatever comes after a later
    /// one is left out, even if it says that it is older.
    pub fn heads_until(&self, signer: &DeviceId, time: i64) -> Heads {
        self.last_to_count(signer, Some(time), &[])
    }

    /// The changes of somebody that count if the person makes no choice when `by` removes them:
    /// everything that has arrived. But if they had shut out `by` themselves, then only what they
    /// did before that.
    pub fn heads_for_removal(&self, signer: &DeviceId, by: &DeviceId) -> Heads {
        self.last_to_count(signer, None, &[by])
    }

    /// The changes of somebody that count after a removal in which the person chooses: those up to a
    /// time as in [`Self::heads_until`], or all that have arrived. In both cases, they end before
    /// the first one that shuts out somebody in `keep`. So these are in again, if nobody else has
    /// shut them out.
    pub fn last_to_count(
        &self,
        signer: &DeviceId,
        until: Option<i64>,
        keep: &[&DeviceId],
    ) -> Heads {
        let against = keep.iter().map(|one| self.graph.cuts_against(one));
        let against: Vec<Set> = against.collect();
        let log = self.logs.get(signer).map_or(&[][..], Vec::as_slice);
        let ends = ends_of(log, |entry| {
            let number = self.graph.number(&entry.id);
            let is_against = number.is_some_and(|number| against.iter().any(|a| a.has(number)));
            !is_against && until.is_none_or(|time| entry.op.at <= time)
        });
        ends.into_iter().take(MAX_ENDS).cloned().collect()
    }

    /// The same without a time, but only of what counted at an earlier moment. Nothing that has
    /// arrived since then is in it, and nothing that did not count.
    pub(crate) fn last_that_counted(
        &self,
        signer: &DeviceId,
        then: &Membership,
        keep: &[&DeviceId],
    ) -> Heads {
        let all = self.last_to_count(signer, None, keep);
        let log: Vec<&Entry> = self.logs.get(signer).into_iter().flatten().collect();
        let left = left_by_all(&log, &[&all]);
        let mut before: HashSet<&OpId> = HashSet::new();
        let mut last = Vec::new();
        for Entry { id, op } in log.into_iter().rev() {
            let is_before = before.contains(id);
            let has_counted = left.contains(id) && then.counts(id);
            if has_counted && !is_before {
                last.push(id);
            }
            if has_counted || is_before {
                before.extend(&op.prev);
            }
        }
        last.into_iter().rev().take(MAX_ENDS).cloned().collect()
    }

    /// What somebody did after these changes, or everything if there are none. New vault keys are
    /// left out, because they follow from the rest.
    pub fn deeds(&self, signer: &DeviceId, after: &Heads) -> Deeds {
        let mut log: Vec<&Entry> = self.logs.get(signer).into_iter().flatten().collect();
        let before = left_by_all(&log, &[after]);
        log.retain(|entry| !before.contains(&entry.id));
        log.sort_by_key(|entry| (entry.op.seq, entry.op.at, &entry.id));
        let mut deeds = Deeds::default();
        for Entry { id, op } in log {
            let what = match &op.action {
                Action::DeviceAdd { key, .. } => What::Added(key.id()),
                Action::RecoverySet { key, .. } => What::NewKit(key.kit_id()),
                Action::DeviceRemove { device, .. } => What::Removed(device.clone()),
                Action::Epoch { .. } | Action::Unknown => continue,
                Action::Put { .. }
                | Action::Delete { .. }
                | Action::Forget { .. }
                | Action::ForgetChat { .. }
                | Action::Approve { .. }
                | Action::Reject { .. } => {
                    deeds.others += 1;
                    continue;
                }
            };
            let event = Event {
                change: Some(id.clone()),
                by: op.dev.clone(),
                at: op.at,
                counts: self.state.membership.counts(id),
            };
            deeds.members.push(Deed { event, what });
        }
        deeds
    }

    /// Who would belong to the brain if this were signed now.
    pub fn preview(&self, by: &DeviceId, action: &Action) -> Membership {
        self.preview_all(by, std::slice::from_ref(action))
    }

    /// The same for several changes, one after the other.
    pub fn preview_all(&self, by: &DeviceId, actions: &[Action]) -> Membership {
        let mut trial = self.trial();
        actions.iter().for_each(|a| trial.add(by, a.clone()));
        trial.membership()
    }

    /// To look at the result after each of several changes.
    pub(crate) fn trial(&self) -> Trial<'_> {
        Trial {
            store: self,
            graph: self.graph.clone(),
            changes: Vec::new(),
        }
    }

    /// Everything that has to be signed to remove a computer with `first`. That can undo removals
    /// that this computer has signed itself. Then somebody could come in again whom the person has
    /// not named in `back`, or more could count of what somebody did who stays out. So they are shut
    /// out once more, and nothing counts then that did not count before. Only of the one in `first`,
    /// more can count, because the person has said how much. Sign all of it in one step, because a
    /// copy that is made in between would give them the new keys.
    pub fn removals(
        &self,
        signer: &DeviceId,
        first: Action,
        back: &BTreeSet<DeviceId>,
    ) -> Vec<Action> {
        let before = &self.state.membership;
        let keep: Vec<&DeviceId> = back.iter().chain([&self.me, signer]).collect();
        let named: BTreeSet<DeviceId> = first.shuts_out().map(|(id, _)| id.clone()).collect();
        let mut trial = self.trial();
        trial.add(signer, first.clone());
        let mut actions = vec![first];
        let mut out: Vec<&DeviceId> = before.members.keys().collect();
        out.retain(|id| !before.belongs(id) && !keep.contains(id));
        loop {
            let after = trial.membership();
            let has_more = |id: &DeviceId| {
                let mut log = self.logs.get(id).into_iter().flatten();
                !named.contains(id)
                    && log.any(|entry| after.counts(&entry.id) && !before.counts(&entry.id))
            };
            let is_wrong = |id: &&DeviceId| after.belongs(id) || has_more(id);
            let (wrong, right): (Vec<_>, Vec<_>) = out.into_iter().partition(is_wrong);
            if wrong.is_empty() {
                return actions;
            }
            for device in wrong {
                let last = self.last_that_counted(device, before, &keep);
                let action = Action::DeviceRemove {
                    device: device.clone(),
                    last,
                };
                trial.add(signer, action.clone());
                actions.push(action);
            }
            out = right;
        }
    }

    /// Look at the brain as if nobody had shut out this device or recovery kit, or somebody through
    /// whom it was brought in, and as if the logs in `ends` stopped at the given changes. From now
    /// on it can only be read here.
    pub fn read_as(&mut self, signer: &DeviceId, ends: BTreeMap<DeviceId, Heads>) {
        let signer = signer.clone();
        self.view = Some(View { signer, ends });
        self.recompute();
    }

    /// How much is used of what a brain can have at most, in percent. With 100, nothing more can be
    /// saved. See rule 10 in the part "Who belongs to the brain" of `docs/design.md`.
    pub fn used(&self) -> usize {
        self.graph.used_with(&[])
    }

    /// Whether there could be no room any more to remove somebody.
    pub fn is_full(&self) -> bool {
        self.graph.is_full()
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.logs.values().flatten()
    }

    /// The changes that count.
    pub fn counted(&self) -> impl Iterator<Item = &Entry> {
        let membership = &self.state.membership;
        self.entries().filter(|entry| membership.counts(&entry.id))
    }

    /// A change as it was signed, and what it says.
    pub(crate) fn find(&self, id: &OpId) -> Option<(&Signed, &Entry)> {
        let (signer, index) = self.graph.find(id)?;
        let signed = self.signed.get(signer)?.get(index)?;
        Some((signed, self.logs.get(signer)?.get(index)?))
    }

    /// These changes and everything that their authors had seen.
    pub(crate) fn with_past<'a>(
        &'a self,
        changes: impl Iterator<Item = &'a OpId>,
    ) -> HashSet<&'a OpId> {
        let mut found = HashSet::new();
        let mut open: Vec<&OpId> = changes.collect();
        while let Some(id) = open.pop() {
            if let Some((_, entry)) = self.find(id)
                && found.insert(&entry.id)
            {
                open.extend(entry.op.names().map(|(_, id)| id));
            }
        }
        found
    }

    /// Only count approvals that were given on this device.
    pub fn set_strict(&mut self, strict: bool) {
        self.trust.only = strict.then(|| self.me.clone());
        self.recompute();
    }

    /// Use another clock, for tests.
    pub fn set_clock(&mut self, clock: fn() -> i64) {
        self.clock = clock;
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    fn recompute(&mut self) {
        let membership = self.members_in(&self.graph, std::iter::empty());
        self.state = State::of(membership, &self.logs, &self.trust);
    }

    /// The members if these changes come in addition. All of them are in the graph.
    fn members_in<'a>(
        &'a self,
        graph: &Graph,
        more: impl Iterator<Item = &'a Entry>,
    ) -> Membership {
        let logs = self.logs.iter();
        let logs = logs.map(|(signer, log)| (signer, log.iter().collect()));
        let mut logs: BTreeMap<&DeviceId, Vec<&Entry>> = logs.collect();
        for entry in more {
            logs.entry(&entry.op.dev).or_default().push(entry);
        }
        Membership::of(&self.genesis, graph, &logs, self.view.as_ref())
    }

    fn ops_dir(&self) -> PathBuf {
        Self::vault_dir(&self.dir).join("ops")
    }

    fn log_file(&self, signer: &DeviceId) -> PathBuf {
        self.ops_dir().join(format!("{signer}.jsonl"))
    }

    /// Read what other running programs added. Returns whether there was anything new.
    pub fn refresh(&mut self) -> Result<bool, StoreError> {
        self.check_place()?;
        let dir = self.ops_dir();
        let mut read = self.read.clone();
        let mut new = Vec::new();
        for entry in fs::read_dir(&dir).at(&dir)? {
            let name = entry.at(&dir)?.file_name();
            let name = name.to_str().and_then(|name| name.strip_suffix(".jsonl"));
            if let Some(signer) = name.and_then(DeviceId::parse) {
                let from = read.get(&signer).copied().unwrap_or(0);
                if let Some(end) = self.read_log(&signer, from, &mut new)? {
                    read.insert(signer, end);
                }
            }
        }
        let blob_dir = Self::vault_dir(&self.dir).join("blobs");
        self.blobs.refresh().at(&blob_dir)?;
        self.read = read;
        let has_new = !new.is_empty() && self.put_in_order(new);
        if has_new {
            self.recompute();
        }
        Ok(has_new)
    }

    /// Read the changes of one signer from a place in the file on. Returns where they end now.
    fn read_log(
        &self,
        signer: &DeviceId,
        from: u64,
        new: &mut Vec<(Signed, Entry)>,
    ) -> Result<Option<u64>, StoreError> {
        let path = self.log_file(signer);
        let Some((lines, end)) = read_new_lines(&path, from).at(&path)? else {
            return Ok(None);
        };
        let damaged = || StoreError::Damaged(path.clone());
        let text = String::from_utf8(lines).map_err(|_| damaged())?;
        for line in text.lines() {
            let signed: Signed = serde_json::from_str(line).map_err(|_| damaged())?;
            let op = signed.read().map_err(|e| match e {
                OpError::Newer => StoreError::Newer,
                _ => damaged(),
            })?;
            if op.dev != *signer {
                return Err(damaged());
            }
            let id = signed.id();
            new.push((signed, Entry { id, op }));
        }
        Ok(Some(end))
    }

    /// Use changes that are in the files, each one after everything that it names. Those that name
    /// something that is not there have to wait. Returns whether there was anything new to use.
    fn put_in_order(&mut self, new: Vec<(Signed, Entry)>) -> bool {
        let all = std::mem::take(&mut self.waiting).into_iter().chain(new);
        let is_here = |id: &OpId| self.graph.has(id);
        let mut waiting = Waiting::new(all, |(_, entry)| &entry.op, is_here);
        let mut has_new = false;
        while let Some((signed, entry)) = waiting.next() {
            // After a crash, a change can be in its file twice.
            if !self.graph.has(&entry.id) {
                waiting.is_here_now(&entry.id);
                self.graph.add(&signed, &entry);
                self.keep(signed, entry);
                has_new = true;
            }
        }
        let rest = waiting.rest();
        self.waiting = rest.filter(|(_, e)| !self.graph.has(&e.id)).collect();
        has_new
    }

    /// Remember a change that is in the graph now.
    fn keep(&mut self, signed: Signed, entry: Entry) {
        let signer = entry.op.dev.clone();
        self.signed.entry(signer.clone()).or_default().push(signed);
        self.logs.entry(signer).or_default().push(entry);
    }

    /// A file with changes that can't be used, because others are missing on this computer. That
    /// happens if somebody brings back only some of the files from a backup.
    pub(crate) fn incomplete_file(&mut self) -> Result<Option<PathBuf>, StoreError> {
        if self.waiting.is_empty() {
            return Ok(None);
        }
        // Not if another program is only in the middle of writing them.
        let _lock = self.hold()?;
        self.refresh()?;
        let first = self.waiting.first();
        Ok(first.map(|(_, entry)| self.log_file(&entry.op.dev)))
    }

    /// Nobody can write as long as the result lives, not even through this store.
    pub fn hold(&self) -> Result<Lock, StoreError> {
        lock(&self.dir.join("lock"), LOCK_WAIT)
    }

    /// Make changes. Other programs can't write until this is done. `work` sees the newest state.
    /// If it fails, nothing is written.
    pub fn write<T, E: From<StoreError>>(
        &mut self,
        work: impl FnOnce(&mut Writer) -> Result<T, E>,
    ) -> Result<T, E> {
        let _lock = self.lock_to_write()?;
        let mut writer = Writer {
            ends: self.graph.ends().clone(),
            store: self,
            blobs: Vec::new(),
            ops: Vec::new(),
        };
        let result = work(&mut writer)?;
        let (blobs, ops) = (writer.blobs, writer.ops);
        // The other computers would not take it in.
        if self.graph.used_with(&ops) > 100 {
            return Err(StoreError::TooMuch.into());
        }
        self.keep_on_disk(blobs, &ops)?;
        if !ops.is_empty() {
            for (signed, entry) in ops {
                self.graph.add(&signed, &entry);
                self.keep(signed, entry);
            }
            self.recompute();
        }
        self.erase_forgotten()?;
        Ok(result)
    }

    /// Fails after [`Self::read_as`].
    pub(crate) fn check_writable(&self) -> Result<(), StoreError> {
        match self.view {
            Some(_) => Err(StoreError::ReadOnly),
            None => Ok(()),
        }
    }

    /// Everything is up to date afterwards.
    fn lock_to_write(&mut self) -> Result<Lock, StoreError> {
        self.check_writable()?;
        let lock = self.hold()?;
        self.refresh()?;
        Ok(lock)
    }

    /// Put contents and changes on the disk. If one file can't be written, [`Self::refresh`] reads
    /// the changes that have reached the others.
    fn keep_on_disk(
        &mut self,
        blobs: Vec<Blob>,
        ops: &[(Signed, Entry)],
    ) -> Result<(), StoreError> {
        // Contents first: a change must never point to something that is not there.
        let blob_dir = Self::vault_dir(&self.dir).join("blobs");
        self.blobs.add(blobs).at(&blob_dir)?;
        let mut read = self.read.clone();
        // Those that follow each other in the same log go into its file together.
        for part in ops.chunk_by(|(_, a), (_, b)| a.op.dev == b.op.dev) {
            let signer = &part[0].1.op.dev;
            let mut lines = String::new();
            for (signed, _) in part {
                lines.push_str(&serde_json::to_string(signed).expect("a change is valid JSON"));
                lines.push('\n');
            }
            let path = self.log_file(signer);
            files::append_lines(&path, &lines).at(&path)?;
            read.insert(signer.clone(), fs::metadata(&path).at(&path)?.len());
        }
        self.read = read;
        Ok(())
    }

    /// Delete the contents of everything that was erased for good, also contents that arrived
    /// after the order to erase.
    fn erase_forgotten(&mut self) -> Result<(), StoreError> {
        let mut gone = self.state.erased.clone();
        for item in self.state.items.values().filter(|i| i.forgotten) {
            for digest in item.versions.iter().filter_map(|v| v.body.as_ref()) {
                if let Some(body) = self.blobs.body(digest) {
                    gone.extend(files_of(&body));
                }
            }
        }
        let blob_dir = Self::vault_dir(&self.dir).join("blobs");
        self.blobs.erase(&gone).at(&blob_dir)?;
        Ok(())
    }

    /// The contents that belong to changes that count, each text followed by its files, without what
    /// was erased. The files of a text that is not here are not known.
    pub(crate) fn contents(&self) -> Vec<Digest> {
        let mut known = HashSet::new();
        let mut contents = Vec::new();
        for text in bodies_of(self.counted()) {
            let body = self.blobs.body(&text);
            let files = body.map(|body| files_of(&body)).unwrap_or_default();
            for digest in std::iter::once(text).chain(files) {
                if !self.state.erased.contains(&digest) && known.insert(digest.clone()) {
                    contents.push(digest);
                }
            }
        }
        contents
    }

    /// Leave out what was erased for good. An edit by a computer that had not heard of it yet can
    /// bring files that the order to erase does not name. They go together with their text.
    pub(crate) fn leave_out_erased(&self, contents: &mut HashMap<Digest, Blob>) {
        let erased = &self.state.erased;
        let texts = contents
            .iter()
            .filter(|(digest, _)| erased.contains(*digest));
        let bodies = texts.filter_map(|(_, blob)| serde_json::from_slice(&blob.data).ok());
        let mut files: HashSet<Digest> = bodies.flat_map(|body| files_of(&body)).collect();
        if !files.is_empty() {
            // Something else could need them.
            for digest in self.contents() {
                files.remove(&digest);
            }
        }
        contents.retain(|digest, _| !erased.contains(digest) && !files.contains(digest));
    }

    /// Take in changes from the storage. Every signature is checked, and a change is only used
    /// when everything it depends on is there. Contents are kept if their change counts, or could
    /// still count when more has arrived.
    pub fn ingest(&mut self, incoming: Incoming) -> Result<Ingested, StoreError> {
        let _lock = self.lock_to_write()?;
        let Incoming { ops, mut blobs } = incoming;
        let taken = take_in(&self.vault, &self.graph, &self.signed, ops);
        let taken = taken.map_err(|_| StoreError::TooMuch)?;
        let new = taken.accepted.iter().map(|(_, entry)| entry);
        let membership = match taken.accepted.is_empty() {
            true => self.state.membership.clone(),
            false => self.members_in(&taken.graph, new.clone()),
        };
        blobs.retain(|digest, blob| blob.digest() == *digest);
        let counted = self.entries().chain(new);
        let counted = counted.filter(|entry| membership.counts(&entry.id));
        let useful = self.take_out(bodies_of(counted).collect(), &mut blobs);
        // Nothing else is kept in the memory. What nobody asks for could be very much.
        let later = self.take_out(taken.wanted_later(), &mut blobs);
        let mut report = taken.report(&membership);
        report.left.blobs = later.into_iter().map(|b| (b.digest(), b)).collect();
        // All that this device has signed here is in its files, and these were read a moment ago.
        report.copied = taken.accepted.iter().any(|(_, e)| e.op.dev == self.me);
        let (graph, mut accepted) = (taken.graph, taken.accepted);
        let graph = match graph {
            Cow::Owned(graph) => Some(graph),
            Cow::Borrowed(_) => None,
        };
        // So every file is only written once. If that stops in between, the rest comes with the next
        // run.
        accepted.sort_by(|(_, a), (_, b)| a.op.dev.cmp(&b.op.dev));
        self.keep_on_disk(useful, &accepted)?;
        if let Some(graph) = graph {
            self.graph = graph;
            for (signed, entry) in accepted {
                self.keep(signed, entry);
            }
            if !self.waiting.is_empty() && self.put_in_order(Vec::new()) {
                self.recompute();
            } else {
                self.state = State::of(membership, &self.logs, &self.trust);
            }
        }
        self.erase_forgotten()?;
        Ok(report)
    }

    /// Take out the contents that are wanted, and the files that belong to them.
    fn take_out(&self, mut wanted: Vec<Digest>, blobs: &mut HashMap<Digest, Blob>) -> Vec<Blob> {
        let mut useful = Vec::new();
        let mut done = BTreeSet::new();
        while let Some(digest) = wanted.pop() {
            if !done.insert(digest.clone()) {
                continue;
            }
            if let Some(blob) = blobs.remove(&digest) {
                if let Ok(body) = serde_json::from_slice::<Body>(&blob.data) {
                    wanted.extend(files_of(&body));
                }
                useful.push(blob);
            } else if !blobs.is_empty()
                && let Some(body) = self.blobs.body(&digest)
            {
                wanted.extend(files_of(&body));
            }
        }
        useful
    }
}

impl Contents for Store {
    fn body(&self, digest: &Digest) -> Option<Arc<Body>> {
        self.blobs.body(digest)
    }
}

/// The contents that changes point to.
pub(crate) fn bodies_of<'a>(
    changes: impl Iterator<Item = &'a Entry>,
) -> impl Iterator<Item = Digest> {
    changes.filter_map(|entry| match &entry.op.action {
        Action::Put { body, .. } => Some(body.clone()),
        _ => None,
    })
}

/// The files that belong to a text.
fn files_of(body: &Body) -> Vec<Digest> {
    body.files.values().map(|file| file.blob.clone()).collect()
}

/// Changes that nobody has signed, on top of those in the store.
pub(crate) struct Trial<'a> {
    store: &'a Store,
    graph: Graph,
    changes: Vec<Entry>,
}

impl Trial<'_> {
    pub fn add(&mut self, by: &DeviceId, action: Action) {
        let op = self.graph.ends().next(by, action, self.store.now());
        let id = OpId::of(op.to_text().as_bytes());
        let entry = Entry { id, op };
        self.graph.add_entry(&entry);
        self.changes.push(entry);
    }

    /// Who would belong to the brain then.
    pub fn membership(&self) -> Membership {
        self.store.members_in(&self.graph, self.changes.iter())
    }
}

/// Collects changes while the lock is held.
pub struct Writer<'a> {
    store: &'a mut Store,
    /// Where the logs end with the changes of this writer.
    ends: Ends,
    blobs: Vec<Blob>,
    ops: Vec<(Signed, Entry)>,
}

impl Writer<'_> {
    /// The state before the changes of this writer.
    pub fn store(&self) -> &Store {
        self.store
    }

    pub fn add_blob(&mut self, data: Vec<u8>) -> Result<Digest, StoreError> {
        if data.len() > crate::blobs::MAX_BLOB {
            return Err(StoreError::TooLarge);
        }
        let blob = Blob::new(data);
        let digest = blob.digest();
        self.blobs.push(blob);
        Ok(digest)
    }

    pub fn add_body(&mut self, body: &Body) -> Result<Digest, StoreError> {
        self.add_blob(serde_json::to_vec(body).expect("a content can be written as JSON"))
    }

    /// Add a content that already has a salt, and with it a name.
    pub(crate) fn add_as_it_is(&mut self, blob: Blob) {
        self.blobs.push(blob);
    }

    /// Sign and add one change of this device. Not if it is out, because nobody would listen.
    pub fn add(&mut self, action: Action) -> Result<OpId, StoreError> {
        let now = self.store.now();
        self.add_at(now, action)
    }

    /// The same for a change that was really made earlier.
    pub(crate) fn add_at(&mut self, at: i64, action: Action) -> Result<OpId, StoreError> {
        let (membership, me) = (&self.store.state.membership, &self.store.me);
        if !membership.belongs(me) {
            return Err(match membership.is_out(me) {
                true => StoreError::Removed,
                false => StoreError::WrongKey,
            });
        }
        let (key, me) = (self.store.key.clone(), me.clone());
        self.sign(&key, me, at, action)
    }

    /// Sign and add one change with a recovery kit that belongs to the brain. That works on every
    /// computer, also on one that is shut out. A kit can only add and remove computers and make a
    /// new kit.
    pub fn add_as(&mut self, kit: &SecretKey, action: Action) -> Result<OpId, StoreError> {
        let id = kit.public().kit_id();
        if !self.store.state.membership.belongs(&id) || !action.is_for_kits() {
            return Err(StoreError::WrongKey);
        }
        let now = self.store.now();
        self.sign(kit, id, now, action)
    }

    fn sign(
        &mut self,
        key: &SecretKey,
        signer: DeviceId,
        at: i64,
        action: Action,
    ) -> Result<OpId, StoreError> {
        let op = self.ends.next(&signer, action, at);
        let signed = Signed::new(&self.store.vault, key, &op);
        if signed.op.len() > MAX_PAYLOAD {
            return Err(StoreError::TooLarge);
        }
        let id = signed.id();
        let entry = Entry { id: id.clone(), op };
        self.ends.add(&entry);
        self.ops.push((signed, entry));
        Ok(id)
    }
}
