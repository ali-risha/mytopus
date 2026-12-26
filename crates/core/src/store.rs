//! The brain's data on this computer: signed changes and their contents, shared safely by all
//! Mytopus programs that run at the same time.
//!
//! Changes are only ever added at the end of a file, one file per device. Whoever writes holds
//! the lock. Reading needs no lock.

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
use crate::ids::{DeviceId, Digest, OpId, VaultId};
use crate::keys::{PublicKey, SecretKey};
use crate::op::{Action, FORMAT, Genesis, MAX_TIME, Op, OpError, Signed, SignedGenesis};
use crate::state::{Contents, Entry, Logs, Membership, State, Trust};

const LOCK_WAIT: Duration = Duration::from_secs(20);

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
    /// Devices whose changes have not arrived completely.
    pub missing: BTreeSet<DeviceId>,
    /// Removed devices that went on, and the last number that counts.
    pub cut: BTreeMap<DeviceId, u64>,
    /// Changes that were thrown away: unreadable, or with a wrong signature.
    pub refused: usize,
    /// Devices with two different changes under the same number. This happens when a computer's
    /// files were copied or restored from an old backup.
    pub forked: BTreeSet<DeviceId>,
    /// Some changes need a newer Mytopus.
    pub newer: bool,
}

/// The brain's data on this computer.
pub struct Store {
    dir: PathBuf,
    vault: VaultId,
    signed_genesis: SignedGenesis,
    genesis: Genesis,
    key: SecretKey,
    me: DeviceId,
    logs: Logs,
    /// The same changes as signed text, for sending them.
    signed: BTreeMap<DeviceId, Vec<Signed>>,
    /// How many bytes of each file were read.
    read: BTreeMap<DeviceId, u64>,
    blobs: Blobs,
    trust: Trust,
    state: State,
    /// Removed devices and replaced kits as the computer that let this one in knew them. Without
    /// this, a stolen computer could show a new one a made-up order of events.
    limits: BTreeMap<DeviceId, u64>,
    clock: fn() -> i64,
}

impl Store {
    fn vault_dir(dir: &Path) -> PathBuf {
        dir.join("vault")
    }

    pub fn exists(dir: &Path) -> bool {
        Self::vault_dir(dir).join("genesis.json").is_file()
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
        let path = vault.join("genesis.json");
        let text = serde_json::to_vec(genesis).expect("the first record can be written as JSON");
        files::replace(&path, &text).at(&path)?;
        Self::open(dir, key)
    }

    pub fn open(dir: &Path, key: SecretKey) -> Result<Self, StoreError> {
        let vault_dir = Self::vault_dir(dir);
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
        let path = vault_dir.join("limits.json");
        let limits = match files::read(&path, 1 << 20).at(&path)? {
            Some(text) => serde_json::from_slice(&text).map_err(|_| StoreError::Damaged(path))?,
            None => BTreeMap::new(),
        };
        let mut store = Self {
            limits,
            dir: dir.to_owned(),
            vault: signed_genesis.id(),
            me: key.public().id(),
            state: State::compute(&genesis, &Logs::new(), &trust),
            signed_genesis,
            genesis,
            key,
            logs: Logs::new(),
            signed: BTreeMap::new(),
            read: BTreeMap::new(),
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

    /// Signed changes of one device, starting after number `after`.
    pub fn signed_after(&self, device: &DeviceId, after: u64) -> &[Signed] {
        let all = self.signed.get(device).map_or(&[][..], Vec::as_slice);
        let skip = usize::try_from(after).unwrap_or(usize::MAX).min(all.len());
        &all[skip..]
    }

    /// The highest number known from each device.
    pub fn heights(&self) -> BTreeMap<DeviceId, u64> {
        self.logs
            .iter()
            .map(|(dev, log)| (dev.clone(), log.len() as u64))
            .collect()
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.logs.values().flatten()
    }

    /// Only count approvals that were given on this device.
    pub fn set_strict(&mut self, strict: bool) {
        self.trust.only = strict.then(|| self.me.clone());
        self.recompute();
    }

    /// Removed devices and replaced recovery kits, with the last of their changes that counts.
    pub fn cuts(&self) -> BTreeMap<DeviceId, u64> {
        let membership = &self.state.membership;
        let mut cuts = self.limits.clone();
        for id in membership.gone() {
            if let Some(cut) = membership.cut(&id) {
                let known = cuts.entry(id).or_insert(cut);
                *known = cut.min(*known);
            }
        }
        cuts
    }

    /// Never take in changes beyond these. Called once, before anything is taken in.
    pub fn set_limits(&mut self, limits: BTreeMap<DeviceId, u64>) -> Result<(), StoreError> {
        let path = Self::vault_dir(&self.dir).join("limits.json");
        let text = serde_json::to_vec(&limits).expect("the limits are valid JSON");
        files::replace(&path, &text).at(&path)?;
        self.limits = limits;
        Ok(())
    }

    /// Use another clock, for tests.
    pub fn set_clock(&mut self, clock: fn() -> i64) {
        self.clock = clock;
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    fn recompute(&mut self) {
        self.state = State::compute(&self.genesis, &self.logs, &self.trust);
    }

    fn ops_dir(&self) -> PathBuf {
        Self::vault_dir(&self.dir).join("ops")
    }

    fn log_file(&self, device: &DeviceId) -> PathBuf {
        self.ops_dir().join(format!("{device}.jsonl"))
    }

    /// Read what other running programs added. Returns whether there was anything new.
    pub fn refresh(&mut self) -> Result<bool, StoreError> {
        let dir = self.ops_dir();
        let mut devices = Vec::new();
        for entry in fs::read_dir(&dir).at(&dir)? {
            let name = entry.at(&dir)?.file_name();
            let id = name
                .to_str()
                .and_then(|n| DeviceId::parse(n.strip_suffix(".jsonl")?));
            devices.extend(id);
        }
        let mut changed = false;
        for device in devices {
            changed |= self.read_log(&device)?;
        }
        let blob_dir = Self::vault_dir(&self.dir).join("blobs");
        self.blobs.refresh().at(&blob_dir)?;
        if changed {
            self.recompute();
        }
        Ok(changed)
    }

    fn read_log(&mut self, device: &DeviceId) -> Result<bool, StoreError> {
        let path = self.log_file(device);
        let from = self.read.get(device).copied().unwrap_or(0);
        let Some((lines, end)) = read_new_lines(&path, from).at(&path)? else {
            return Ok(false);
        };
        let damaged = || StoreError::Damaged(path.clone());
        let text = String::from_utf8(lines).map_err(|_| damaged())?;
        for line in text.lines() {
            let signed: Signed = serde_json::from_str(line).map_err(|_| damaged())?;
            let op = signed.read().map_err(|e| match e {
                OpError::Newer => StoreError::Newer,
                _ => damaged(),
            })?;
            let log = self.logs.entry(device.clone()).or_default();
            if op.dev != *device
                || op.seq != log.len() as u64 + 1
                || op.prev.as_ref() != log.last().map(|e| &e.id)
            {
                return Err(damaged());
            }
            log.push(Entry {
                id: signed.id(),
                op,
            });
            self.signed.entry(device.clone()).or_default().push(signed);
        }
        self.read.insert(device.clone(), end);
        Ok(true)
    }

    /// Make changes. Other programs can't write until this is done. `work` sees the newest state.
    /// If it fails, nothing is written.
    pub fn write<T, E: From<StoreError>>(
        &mut self,
        work: impl FnOnce(&mut Writer) -> Result<T, E>,
    ) -> Result<T, E> {
        let _lock = lock(&self.dir.join("lock"), LOCK_WAIT)?;
        self.refresh()?;
        let mut writer = Writer {
            store: self,
            blobs: Vec::new(),
            ops: Vec::new(),
        };
        let result = work(&mut writer)?;
        let (blobs, ops) = (writer.blobs, writer.ops);
        self.commit(blobs, ops)?;
        Ok(result)
    }

    fn commit(&mut self, blobs: Vec<Blob>, ops: Vec<(Signed, Entry)>) -> Result<(), StoreError> {
        // Contents first: a change must never point to something that is not there.
        let blob_dir = Self::vault_dir(&self.dir).join("blobs");
        self.blobs.add(blobs).at(&blob_dir)?;
        self.append(ops)?;
        self.erase_forgotten()
    }

    /// Write changes that were already checked. If one file can't be written, the changes that
    /// reached the others still count, because they are on the disk now.
    fn append(&mut self, ops: Vec<(Signed, Entry)>) -> Result<(), StoreError> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut by_device: BTreeMap<DeviceId, Vec<(Signed, Entry)>> = BTreeMap::new();
        for (signed, entry) in ops {
            let device = by_device.entry(entry.op.dev.clone()).or_default();
            device.push((signed, entry));
        }
        let mut changes = by_device.into_iter();
        let result = changes.try_for_each(|(device, ops)| self.append_log(device, ops));
        self.recompute();
        result
    }

    /// Write changes of one device. What is known about its file only changes when all of them are
    /// in it. After an error, [`Self::refresh`] reads what got there.
    fn append_log(
        &mut self,
        device: DeviceId,
        ops: Vec<(Signed, Entry)>,
    ) -> Result<(), StoreError> {
        let mut lines = String::new();
        for (signed, _) in &ops {
            lines.push_str(&serde_json::to_string(signed).expect("a change is valid JSON"));
            lines.push('\n');
        }
        let path = self.log_file(&device);
        files::append_lines(&path, &lines).at(&path)?;
        let len = fs::metadata(&path).at(&path)?.len();
        let log = self.logs.entry(device.clone()).or_default();
        let signed_log = self.signed.entry(device.clone()).or_default();
        for (signed, entry) in ops {
            log.push(entry);
            signed_log.push(signed);
        }
        self.read.insert(device, len);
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

    /// The contents that changes point to, each text followed by its files, without what was
    /// erased. The files of a text that is not here are not known.
    pub(crate) fn contents(&self) -> Vec<Digest> {
        let mut known = HashSet::new();
        let mut contents = Vec::new();
        for text in bodies_of(self.entries()) {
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
    /// when everything it depends on is there.
    pub fn ingest(&mut self, incoming: Incoming) -> Result<Ingested, StoreError> {
        let _lock = lock(&self.dir.join("lock"), LOCK_WAIT)?;
        self.refresh()?;
        let mut report = Ingested::default();

        // Sort the changes by device and number, and leave out what is already known.
        let mut open: BTreeMap<DeviceId, BTreeMap<u64, (Signed, Entry)>> = BTreeMap::new();
        for signed in incoming.ops {
            let op = match signed.read() {
                Ok(op) => op,
                Err(OpError::Newer) => {
                    report.newer = true;
                    continue;
                }
                Err(_) => {
                    report.refused += 1;
                    continue;
                }
            };
            let id = signed.id();
            let known = usize::try_from(op.seq - 1)
                .ok()
                .and_then(|i| self.logs.get(&op.dev)?.get(i));
            match known {
                Some(known) if known.id == id => {}
                Some(_) => {
                    // Only a real signature shows that the device made two different changes.
                    let keys = self.known_keys([].into_iter());
                    if keys
                        .get(&op.dev)
                        .is_some_and(|k| signed.verify(&self.vault, k))
                    {
                        report.forked.insert(op.dev);
                    } else {
                        report.refused += 1;
                    }
                }
                None => {
                    let entry = Entry { id, op };
                    let device = open.entry(entry.op.dev.clone()).or_default();
                    device.insert(entry.op.seq, (signed, entry));
                }
            }
        }

        let keys = self.known_keys(open.values().flat_map(|d| d.values().map(|(_, e)| e)));
        let mut accepted: Vec<(Signed, Entry)> = Vec::new();
        let mut logs = self.logs.clone();
        let mut membership = self.state.membership.clone();
        let limits = self.limits.clone();
        let cut = |membership: &Membership, device: &DeviceId| {
            let limit = limits.get(device).copied();
            [membership.cut(device), limit].into_iter().flatten().min()
        };
        loop {
            let mut progress = false;
            for (device, changes) in &mut open {
                while let Some(mut first) = changes.first_entry() {
                    let (signed, entry) = first.get_mut();
                    let log = logs.entry(device.clone()).or_default();
                    let op = &entry.op;
                    if op.seq != log.len() as u64 + 1 {
                        break;
                    }
                    // The change that adds this device may still be on its way, and a removal can
                    // turn out to be void. So neither is a reason to throw anything away here.
                    let Some(key) = keys.get(device) else { break };
                    if cut(&membership, device).is_some_and(|cut| op.seq > cut) {
                        break;
                    }
                    let follows = op.prev.as_ref() == log.last().map(|e| &e.id);
                    if !follows || !signed.verify(&self.vault, key) {
                        // Nothing after a refused change can be right either.
                        report.refused += changes.len();
                        changes.clear();
                        break;
                    }
                    let ready = op.seen.iter().all(|(other, seen)| {
                        let have = logs.get(other).map_or(0, |l| l.len() as u64);
                        have >= *seen || cut(&membership, other).is_some_and(|cut| have >= cut)
                    });
                    if !ready {
                        break;
                    }
                    let (signed, entry) = first.remove();
                    let changes_members = entry.op.action.is_membership();
                    logs.entry(device.clone()).or_default().push(entry.clone());
                    accepted.push((signed, entry));
                    if changes_members {
                        membership = Membership::compute(&self.genesis, &logs);
                    }
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        let height = |device: &DeviceId| logs.get(device).map_or(0, |l| l.len() as u64);
        let cut = |device: &DeviceId| cut(&membership, device);
        let mut wanted_later = Vec::new();
        for (device, mut changes) in open {
            if let Some(cut) = cut(&device)
                && !changes.split_off(&(cut + 1)).is_empty()
            {
                report.cut.insert(device.clone(), cut);
            }
            let Some((first, (_, entry))) = changes.first_key_value() else {
                continue;
            };
            if *first != height(&device) + 1 || !keys.contains_key(&device) {
                report.missing.insert(device.clone());
            }
            for (other, seen) in &entry.op.seen {
                let have = height(other);
                if have < *seen && cut(other).is_none_or(|cut| have < cut) {
                    report.missing.insert(other.clone());
                }
            }
            wanted_later.extend(bodies_of(changes.values().map(|(_, entry)| entry)));
            let waiting = changes.into_values().map(|(signed, _)| signed);
            report.left.ops.extend(waiting);
        }

        report.added = accepted.len();
        let mut blobs = incoming.blobs;
        blobs.retain(|digest, blob| blob.digest() == *digest);
        let new = accepted.iter().map(|(_, entry)| entry);
        let wanted = bodies_of(self.entries().chain(new)).collect();
        let useful = self.take_out(wanted, &mut blobs);
        // Nothing else is kept in the memory. What nobody asks for could be very much.
        let later = self.take_out(wanted_later, &mut blobs);
        report.left.blobs = later.into_iter().map(|b| (b.digest(), b)).collect();
        self.commit(useful, accepted)?;
        Ok(report)
    }

    /// Public keys of all devices, also of those that would only be added by `new` changes. The
    /// id of a device is a hash of its key, so a wrong key can't get in here.
    fn known_keys<'a>(
        &'a self,
        new: impl Iterator<Item = &'a Entry>,
    ) -> HashMap<DeviceId, PublicKey> {
        let first = [&self.genesis.device, &self.genesis.recovery].map(|k| (k.id(), k.clone()));
        self.entries()
            .chain(new)
            .filter_map(|e| match &e.op.action {
                Action::DeviceAdd { key, .. } | Action::RecoverySet { key, .. } => {
                    Some((key.id(), key.clone()))
                }
                _ => None,
            })
            .chain(first)
            .collect()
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
fn bodies_of<'a>(changes: impl Iterator<Item = &'a Entry>) -> impl Iterator<Item = Digest> {
    changes.filter_map(|entry| match &entry.op.action {
        Action::Put { body, .. } => Some(body.clone()),
        _ => None,
    })
}

/// The files that belong to a text.
fn files_of(body: &Body) -> Vec<Digest> {
    body.files.values().map(|file| file.blob.clone()).collect()
}

/// Collects changes while the lock is held.
pub struct Writer<'a> {
    store: &'a mut Store,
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

    /// Sign and add one change of this device.
    pub fn add(&mut self, action: Action) -> Result<OpId, StoreError> {
        let key = self.store.key.clone();
        self.add_as(&key, action)
    }

    /// Sign and add one change with another key, which must be the recovery kit's.
    pub fn add_as(&mut self, key: &SecretKey, action: Action) -> Result<OpId, StoreError> {
        let dev = key.public().id();
        let store = &*self.store;
        let own = self.ops.iter().filter(|(_, e)| e.op.dev == dev);
        let last = own
            .map(|(_, e)| e)
            .next_back()
            .or_else(|| store.logs.get(&dev)?.last());
        let seq = last.map_or(1, |e| e.op.seq + 1);
        let membership = &store.state.membership;
        if !membership.accepts(&dev, seq) && dev != membership.recovery_id {
            return Err(if membership.members.contains_key(&dev) {
                StoreError::Removed
            } else {
                StoreError::WrongKey
            });
        }
        let mut seen = store.heights();
        for (_, entry) in &self.ops {
            seen.insert(entry.op.dev.clone(), entry.op.seq);
        }
        seen.remove(&dev);
        // Always later than the previous one, even if the clock was set back.
        let next = last.map_or(0, |e| e.op.at + 1);
        let op = Op {
            v: FORMAT,
            seq,
            prev: last.map(|e| e.id.clone()),
            seen,
            at: next.max(store.now()).min(MAX_TIME),
            dev,
            action,
        };
        let signed = Signed::new(&store.vault, key, &op);
        if signed.op.len() > crate::op::MAX_PAYLOAD {
            return Err(StoreError::TooLarge);
        }
        let id = signed.id();
        self.ops.push((signed, Entry { id: id.clone(), op }));
        Ok(id)
    }
}
