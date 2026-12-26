//! Keeps this computer and the encrypted copy in the storage up to date.
//!
//! The storage is not trusted. It only ever gets encrypted files with random names, and nothing
//! it returns is used before the encryption, the signatures and the order of the changes were
//! checked. Files are never changed in place.
//!
//! Everything here can stop at any point, for example when the network fails. The next run
//! continues, and doing something twice is harmless.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::body::Body;
use crate::files;
use crate::ids::{DeviceId, Digest, hex, random_bytes};
use crate::keys::{KeyError, VaultKey};
use crate::op::{Action, FORMAT, Signed, SignedGenesis};
use crate::pack::{FULL, MAX_SEALED, Pack, PackError, open_with};
use crate::remote::{Remote, RemoteError, RemoteFile};
use crate::ring::{MAX_WRAPPED, Ring, RingError, parse_wrapped_name, wrapped_name};
use crate::store::{Incoming, Store, StoreError, lock};

/// The only file that is not encrypted: a format number and a random id.
const MARKER: &str = "mytopus.json";
/// The first signed record, encrypted with a vault key.
const BRAIN: &str = "brain.age";
const KEYS: &str = "keys/";
const PACKS: &str = "packs/";
const MAX_SMALL: u64 = 256 << 10;
/// Read this much from the storage before the changes are taken in.
const BATCH: u64 = 16 << 20;
/// The same for the text that is in these files.
const UNPACKED: usize = 64 << 20;
/// Merge this computer's small packs when there are so many of them.
const MANY_PACKS: usize = 40;
const SMALL_PACK: u64 = 256 << 10;
/// Another computer only finishes erasing in the storage if the one that started it did not.
const ERASE_FOR_OTHERS_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("The storage has a problem: {0}")]
    Remote(#[from] RemoteError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("A file of the brain can't be used: {0}")]
    Io(#[from] io::Error),
    #[error("A key can't be used: {0}")]
    Key(#[from] KeyError),
    #[error("This place already has the brain of somebody else, or an older one of yours.")]
    OtherBrain,
    #[error("The copy in this place is not complete yet.")]
    Incomplete,
    #[error("The copy was written by a newer version of Mytopus. Please update Mytopus.")]
    Newer,
}

impl From<RingError> for SyncError {
    fn from(error: RingError) -> Self {
        match error {
            RingError::Io(e) => Self::Io(e),
            RingError::Key(e) => Self::Key(e),
        }
    }
}

/// What a run did, and what the person should know.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Another Mytopus program is doing it at the moment.
    pub busy: bool,
    pub received: usize,
    pub sent: usize,
    /// Computers whose changes have not arrived completely.
    pub missing: BTreeSet<DeviceId>,
    /// Records in the storage that are not from the person's computers. They were ignored.
    pub refused: usize,
    /// Computers that exist twice, because their files were copied or restored.
    pub forked: BTreeSet<DeviceId>,
    /// This computer has not received the newest key yet, so it can't send its changes.
    pub no_key: bool,
    /// Files that can't be opened.
    pub unreadable: usize,
    /// Texts and files of known changes that have not arrived, or that are damaged on this computer
    /// and not in the storage either.
    pub missing_contents: usize,
    /// This computer was removed from the brain.
    pub removed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    mytopus: u32,
    id: String,
}

/// What is known about the files in the storage. Kept in `vault/remote.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Notes {
    /// Random id of the storage. When it is another one, everything starts from the beginning.
    storage: String,
    /// The storage has this brain and not another one.
    #[serde(default)]
    checked: bool,
    #[serde(default)]
    packs: BTreeMap<String, PackNote>,
    #[serde(default)]
    bad: BTreeMap<String, BadNote>,
    /// Computers whose changes were not complete in the last run that read something.
    #[serde(default)]
    missing: BTreeSet<DeviceId>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PackNote {
    size: u64,
    /// First and last numbers of the changes in it, by device.
    ops: BTreeMap<DeviceId, Vec<(u64, u64)>>,
    /// Beginning of the hashes of the contents in it.
    blobs: BTreeSet<String>,
    #[serde(default)]
    mine: bool,
    /// Some of its changes need others that have not arrived. A copy is in `vault/inbox`.
    #[serde(default)]
    waiting: bool,
    /// Removed computers whose changes in this pack don't count, and the last number that does.
    /// If that turns out to be different, the pack is read again.
    #[serde(default)]
    cut: BTreeMap<DeviceId, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BadNote {
    size: u64,
    tries: u32,
    /// Try again after this time.
    after: i64,
    /// Number of keys this computer had. With a new key it is worth another try.
    keys: usize,
}

/// Enough of a hash to recognize a content.
fn mark(digest: &Digest) -> String {
    digest.as_str()[..16].to_owned()
}

impl PackNote {
    fn of(pack: &Pack, size: u64, mine: bool) -> Self {
        let mut numbers: BTreeMap<DeviceId, BTreeSet<u64>> = BTreeMap::new();
        for op in pack.ops.iter().filter_map(|s| s.read().ok()) {
            numbers.entry(op.dev).or_default().insert(op.seq);
        }
        let mut ops = BTreeMap::new();
        for (device, numbers) in numbers {
            let mut ranges: Vec<(u64, u64)> = Vec::new();
            for n in numbers {
                match ranges.last_mut() {
                    Some((_, last)) if *last + 1 == n => *last = n,
                    _ => ranges.push((n, n)),
                }
            }
            ops.insert(device, ranges);
        }
        Self {
            size,
            ops,
            blobs: pack.blobs.keys().map(mark).collect(),
            mine,
            waiting: false,
            cut: BTreeMap::new(),
        }
    }

    fn has(&self, device: &DeviceId, number: u64) -> bool {
        self.ops
            .get(device)
            .is_some_and(|r| r.iter().any(|(a, b)| (*a..=*b).contains(&number)))
    }
}

/// Look at a storage place without changing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Empty,
    /// There is a brain that the given keys open.
    Ours,
    /// There is a brain, but it is another one, or no key was given.
    Other,
}

/// Find out whether there is a brain in a storage place.
pub fn look(remote: &dyn Remote, store: Option<(&Store, &Ring)>) -> Result<Place, SyncError> {
    if read_marker(remote)?.is_none() {
        return if remote.list(PACKS)?.is_empty() && remote.list(KEYS)?.is_empty() {
            Ok(Place::Empty)
        } else {
            Err(SyncError::Incomplete)
        };
    }
    let Some((store, ring)) = store else {
        return Ok(Place::Other);
    };
    match read_brain(remote, ring.keys()) {
        Ok(genesis) if genesis.id() == *store.vault() => Ok(Place::Ours),
        Ok(_) | Err(SyncError::OtherBrain) => Ok(Place::Other),
        Err(e) => Err(e),
    }
}

fn read_marker(remote: &dyn Remote) -> Result<Option<Marker>, SyncError> {
    let data = match remote.get(MARKER, MAX_SMALL) {
        Ok(data) => data,
        Err(RemoteError::NotFound(_)) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let marker: Marker = serde_json::from_slice(&data).map_err(|_| SyncError::Incomplete)?;
    if marker.mytopus > FORMAT {
        return Err(SyncError::Newer);
    }
    Ok(Some(marker))
}

/// Read the first record of the brain in the storage and check its signatures.
pub(crate) fn read_brain<'a>(
    remote: &dyn Remote,
    keys: impl Iterator<Item = &'a VaultKey>,
) -> Result<SignedGenesis, SyncError> {
    let data = match remote.get(BRAIN, MAX_SMALL) {
        Ok(data) => data,
        Err(RemoteError::NotFound(_)) => return Err(SyncError::Incomplete),
        Err(e) => return Err(e.into()),
    };
    let (_, opened) = open_with(keys, &data, MAX_SMALL).map_err(|_| SyncError::OtherBrain)?;
    let genesis: SignedGenesis =
        serde_json::from_slice(&opened).map_err(|_| SyncError::OtherBrain)?;
    genesis.read().map_err(|_| SyncError::OtherBrain)?;
    Ok(genesis)
}

/// Fetch all wrapped vault keys for one holder.
pub(crate) fn wrapped_for(
    remote: &dyn Remote,
    holder: &DeviceId,
) -> Result<Vec<(String, Vec<u8>)>, SyncError> {
    let mut found = Vec::new();
    for file in remote.list(KEYS)? {
        let name = file.name.strip_prefix(KEYS).unwrap_or_default();
        if parse_wrapped_name(name).is_some_and(|(_, h)| h == *holder) {
            match remote.get(&file.name, MAX_WRAPPED) {
                Ok(data) => found.push((name.to_owned(), data)),
                Err(RemoteError::NotFound(_) | RemoteError::TooLarge(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(found)
}

/// Bring this computer and the storage to the same state.
pub fn sync(store: &mut Store, ring: &mut Ring, remote: &dyn Remote) -> Result<Report, SyncError> {
    let _lock = match lock(&store.dir().join("sync.lock"), Duration::ZERO) {
        Ok(lock) => lock,
        Err(StoreError::Busy) => {
            return Ok(Report {
                busy: true,
                ..Report::default()
            });
        }
        Err(e) => return Err(e.into()),
    };
    let mut run = Run::start(store, ring, remote, true)?;
    run.pull()?;
    if run.is_member() {
        run.share_keys()?;
        run.erase()?;
        run.push()?;
        run.merge_small()?;
    } else {
        let me = run.store.me();
        run.report.removed = run.store.state().membership.members.contains_key(me);
    }
    Ok(run.report)
}

/// Only take in what is in the storage. For a computer that is not part of the brain yet.
pub(crate) fn pull(
    store: &mut Store,
    ring: &mut Ring,
    remote: &dyn Remote,
) -> Result<Report, SyncError> {
    let mut run = Run::start(store, ring, remote, false)?;
    run.pull()?;
    Ok(run.report)
}

struct Run<'a> {
    store: &'a mut Store,
    ring: &'a mut Ring,
    remote: &'a dyn Remote,
    notes: Notes,
    report: Report,
}

impl<'a> Run<'a> {
    fn start(
        store: &'a mut Store,
        ring: &'a mut Ring,
        remote: &'a dyn Remote,
        may_create: bool,
    ) -> Result<Self, SyncError> {
        store.refresh()?;
        ring.refresh(&store.key().clone())?;
        let notes = files::read(&notes_file(store), 1 << 30)?
            .and_then(|data| serde_json::from_slice::<Notes>(&data).ok())
            .unwrap_or_default();
        let mut run = Self {
            store,
            ring,
            remote,
            notes,
            report: Report::default(),
        };
        let marker = match read_marker(remote)? {
            Some(marker) => marker,
            None => {
                let has_files = !remote.list(PACKS)?.is_empty() || !remote.list(KEYS)?.is_empty();
                if has_files || !may_create {
                    // A cloud drive that has not finished its own work yet, or somebody deleted
                    // the marker. Writing now could mix two brains.
                    return Err(SyncError::Incomplete);
                }
                run.create_marker()?
            }
        };
        if run.notes.storage != marker.id {
            run.notes = Notes {
                storage: marker.id,
                ..Notes::default()
            };
        }
        run.fetch_keys()?;
        run.check_brain(may_create)?;
        Ok(run)
    }

    fn create_marker(&self) -> Result<Marker, SyncError> {
        let marker = Marker {
            mytopus: FORMAT,
            id: hex(&random_bytes::<16>()),
        };
        let data = serde_json::to_vec(&marker).expect("the marker is valid JSON");
        match self.remote.put_new(MARKER, &data) {
            Ok(()) => Ok(marker),
            // Another computer was faster.
            Err(RemoteError::AlreadyExists(_)) => {
                read_marker(self.remote)?.ok_or(SyncError::Incomplete)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Make sure the storage has this brain and not another one.
    fn check_brain(&mut self, may_create: bool) -> Result<(), SyncError> {
        if self.notes.checked {
            return Ok(());
        }
        match read_brain(self.remote, self.ring.keys()) {
            Ok(genesis) if genesis.id() == *self.store.vault() => {}
            Ok(_) => return Err(SyncError::OtherBrain),
            Err(SyncError::Incomplete) if may_create => {
                let has_files = !self.remote.list(PACKS)?.is_empty();
                let key = self.ring.current(&self.store.state().membership);
                let (false, Some(key)) = (has_files, key) else {
                    return Err(SyncError::Incomplete);
                };
                let genesis = serde_json::to_vec(self.store.signed_genesis())
                    .expect("the first record is valid JSON");
                match self.remote.put_new(BRAIN, &key.seal(&genesis)?) {
                    Ok(()) => {}
                    Err(RemoteError::AlreadyExists(_)) => return Err(SyncError::Incomplete),
                    Err(e) => return Err(e.into()),
                }
            }
            Err(e) => return Err(e),
        }
        self.notes.checked = true;
        self.save_notes()
    }

    fn save_notes(&self) -> Result<(), SyncError> {
        let data = serde_json::to_vec(&self.notes).expect("the notes are valid JSON");
        Ok(files::replace(&notes_file(self.store), &data)?)
    }

    fn inbox(&self, name: &str) -> PathBuf {
        let file = name.strip_prefix(PACKS).unwrap_or(name).replace('/', "-");
        self.store.dir().join("vault").join("inbox").join(file)
    }

    fn is_member(&self) -> bool {
        let me = self.store.me();
        self.store
            .state()
            .membership
            .active()
            .any(|(id, _)| id == me)
    }

    /// Fetch vault keys that were wrapped for this computer.
    fn fetch_keys(&mut self) -> Result<(), SyncError> {
        let me = self.store.me().clone();
        let known: HashSet<String> = self
            .ring
            .names()?
            .into_iter()
            .map(|(key, holder)| wrapped_name(&key, &holder))
            .collect();
        let new = self.remote.list(KEYS)?.into_iter().any(|file| {
            let name = file.name.strip_prefix(KEYS).unwrap_or_default();
            !known.contains(name) && parse_wrapped_name(name).is_some_and(|(_, h)| h == me)
        });
        if !new {
            return Ok(());
        }
        for (name, data) in wrapped_for(self.remote, &me)? {
            let Some((key, holder)) = parse_wrapped_name(&name) else {
                continue;
            };
            // Only keep what really is this key, so that a wrong file can be replaced later.
            let fits = VaultKey::unwrap(self.store.key(), &data).is_ok_and(|k| *k.id() == key);
            if fits && !known.contains(&name) {
                self.ring.store_wrapped(&key, &holder, &data)?;
            }
        }
        self.ring.refresh(&self.store.key().clone())?;
        Ok(())
    }

    /// Take in everything that is new in the storage.
    fn pull(&mut self) -> Result<(), SyncError> {
        let listed: BTreeMap<String, RemoteFile> = self
            .remote
            .list(PACKS)?
            .into_iter()
            .map(|f| (f.name.clone(), f))
            .collect();
        // Packs that were merged or rewritten by their owner are gone.
        let gone: Vec<String> = self
            .notes
            .packs
            .iter()
            .filter(|(name, note)| !listed.contains_key(*name) && !note.waiting)
            .map(|(name, _)| name.clone())
            .collect();
        for name in &gone {
            self.notes.packs.remove(name);
        }
        let cuts = self.store.cuts();
        self.notes
            .packs
            .retain(|_, note| note.cut.iter().all(|(dev, cut)| cuts.get(dev) == Some(cut)));
        self.notes.bad.retain(|name, _| listed.contains_key(name));

        let now = self.store.now();
        let keys = self.ring.keys().count();
        let mut new: Vec<&RemoteFile> = listed
            .values()
            .filter(|f| !self.notes.packs.contains_key(&f.name))
            .filter(|f| {
                self.notes
                    .bad
                    .get(&f.name)
                    .is_none_or(|bad| bad.size != f.size || bad.keys != keys || bad.after <= now)
            })
            .collect();
        new.sort_by_key(|f| (claimed_size(f), f.name.clone()));
        self.report.missing = self.notes.missing.clone();
        if !new.is_empty() {
            let mut left = self.read_inbox()?;
            let mut rest = new.as_slice();
            while !rest.is_empty() {
                let mut size = 0_u64;
                let fitting = rest.iter().take_while(|f| {
                    size = size.saturating_add(claimed_size(f));
                    size <= BATCH
                });
                let (batch, later) = rest.split_at(fitting.count().max(1));
                rest = later;
                left = self.read_batch(batch, left)?;
            }
        } else if !gone.is_empty() {
            self.save_notes()?;
        }
        self.fetch_missing(&listed)?;
        self.report.unreadable = self.notes.bad.len();
        Ok(())
    }

    /// Contents that changes point to and that are not here, or are damaged.
    fn missing_contents(&self) -> Vec<Digest> {
        let mut missing = self.store.contents();
        missing.retain(|digest| !self.store.blobs().has(digest));
        missing
    }

    /// Read packs again for contents that are missing here. They are damaged, or they came before
    /// the change that they belong to.
    fn fetch_missing(&mut self, listed: &BTreeMap<String, RemoteFile>) -> Result<(), SyncError> {
        let mut missing = self.missing_contents();
        // First the texts, then the files that they name.
        for _ in 0..2 {
            if missing.is_empty() {
                break;
            }
            let marks: HashMap<String, &Digest> = missing.iter().map(|d| (mark(d), d)).collect();
            let mut has_read = false;
            for file in listed.values() {
                let note = self.notes.packs.get(&file.name);
                let held = note.into_iter().flat_map(|note| &note.blobs);
                let wanted: Vec<&Digest> = held
                    .filter_map(|mark| marks.get(mark).copied())
                    .filter(|digest| !self.store.blobs().has(digest))
                    .collect();
                if wanted.is_empty() {
                    continue;
                }
                has_read = true;
                let data = self.remote.get(&file.name, claimed_size(file));
                let Some((_, pack)) = self.open(file, data)? else {
                    continue;
                };
                if let Some(note) = self.notes.packs.get_mut(&file.name) {
                    // If the pack does not have it, whoever has it sends it again.
                    let not_there = wanted.into_iter().filter(|d| !pack.blobs.contains_key(*d));
                    for digest in not_there {
                        note.blobs.remove(&mark(digest));
                    }
                }
                self.store.ingest(Incoming {
                    ops: Vec::new(),
                    blobs: pack.blobs,
                })?;
            }
            if !has_read {
                break;
            }
            self.save_notes()?;
            missing = self.missing_contents();
        }
        self.report.missing_contents = missing.len();
        Ok(())
    }

    /// Changes that waited for others in an earlier run.
    fn read_inbox(&mut self) -> Result<Incoming, SyncError> {
        let mut left = Incoming::default();
        let waiting: Vec<String> = self
            .notes
            .packs
            .iter()
            .filter(|(_, note)| note.waiting)
            .map(|(name, _)| name.clone())
            .collect();
        let mut size = 0;
        for name in waiting {
            let data = files::read(&self.inbox(&name), MAX_SEALED)?;
            let pack = data
                .as_ref()
                .and_then(|d| Pack::open(self.store.vault(), self.ring.keys(), d).ok());
            match pack {
                Some(pack) => {
                    size += pack.size();
                    left.ops.extend(pack.ops);
                    left.blobs.extend(pack.blobs);
                    // Only keep what is still of use.
                    if size > UNPACKED {
                        left = self.take_in(Vec::new(), left)?;
                        size = 0;
                    }
                }
                // Read it from the storage again.
                None => {
                    self.notes.packs.remove(&name);
                }
            }
        }
        Ok(left)
    }

    /// Read some files, and take in what is in them. Returns what waits for something else.
    fn read_batch(
        &mut self,
        batch: &[&RemoteFile],
        mut left: Incoming,
    ) -> Result<Incoming, SyncError> {
        // They are in the memory together, so none may be larger than the storage says.
        let wanted = batch.iter().map(|f| (f.name.as_str(), claimed_size(f)));
        let wanted: Vec<(&str, u64)> = wanted.collect();
        let mut packs = Vec::new();
        let mut size = 0;
        for (file, data) in batch.iter().zip(fetch(self.remote, &wanted)) {
            if let Some((data, pack)) = self.open(file, data)? {
                size += pack.size();
                packs.push((*file, data, pack));
            }
            // A small file can become very large when it is unpacked.
            if size > UNPACKED {
                left = self.take_in(std::mem::take(&mut packs), left)?;
                size = 0;
            }
        }
        if packs.is_empty() {
            self.save_notes()?;
            return Ok(left);
        }
        self.take_in(packs, left)
    }

    /// Open a pack that was fetched. `None` if it is gone or can't be used.
    fn open(
        &mut self,
        file: &RemoteFile,
        data: Result<Vec<u8>, RemoteError>,
    ) -> Result<Option<(Vec<u8>, Pack)>, SyncError> {
        let data = match data {
            Ok(data) => data,
            // Its owner merged it with others a moment ago.
            Err(RemoteError::NotFound(_)) => return Ok(None),
            Err(RemoteError::TooLarge(_)) => {
                self.note_bad(file);
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        match Pack::open(self.store.vault(), self.ring.keys(), &data) {
            Ok(pack) => Ok(Some((data, pack))),
            Err(PackError::Newer) => Err(SyncError::Newer),
            Err(PackError::CantOpen | PackError::Damaged | PackError::OtherBrain) => {
                self.note_bad(file);
                Ok(None)
            }
        }
    }

    /// Take in opened packs together with what waited so far. Returns what waits now.
    fn take_in(
        &mut self,
        packs: Vec<(&RemoteFile, Vec<u8>, Pack)>,
        mut incoming: Incoming,
    ) -> Result<Incoming, SyncError> {
        let mut read = Vec::new();
        for (file, data, pack) in packs {
            let note = PackNote::of(&pack, file.size, false);
            incoming.ops.extend(pack.ops);
            incoming.blobs.extend(pack.blobs);
            read.push((file.name.clone(), note, data));
        }
        let result = self.store.ingest(incoming)?;
        if result.newer {
            // Read everything again after the update.
            return Err(SyncError::Newer);
        }
        self.report.received += result.added;
        self.report.refused += result.refused;
        self.report.forked.extend(result.forked);
        self.report.missing = result.missing.clone();
        self.notes.missing = result.missing;
        let waiting: BTreeSet<(DeviceId, u64)> = result
            .left
            .ops
            .iter()
            .filter_map(|s| s.read().ok())
            .map(|op| (op.dev, op.seq))
            .collect();
        let waits = |note: &PackNote| waiting.iter().any(|(dev, n)| note.has(dev, *n));
        for (name, mut note, data) in read {
            note.waiting = waits(&note);
            note.cut = result.cut.clone();
            note.cut.retain(|dev, cut| {
                let ranges = note.ops.get(dev);
                ranges.is_some_and(|r| r.iter().any(|(_, last)| last > cut))
            });
            if note.waiting {
                files::replace(&self.inbox(&name), &data)?;
            }
            self.notes.bad.remove(&name);
            self.notes.packs.insert(name, note);
        }
        let done: Vec<String> = self
            .notes
            .packs
            .iter()
            .filter(|(_, note)| note.waiting && !waits(note))
            .map(|(name, _)| name.clone())
            .collect();
        for name in done {
            files::remove(&self.inbox(&name))?;
            if let Some(note) = self.notes.packs.get_mut(&name) {
                note.waiting = false;
            }
        }
        self.save_notes()?;
        Ok(result.left)
    }

    /// Remember that a pack can't be used, and don't count on it any more. Then whoever has what was
    /// in it sends it again. If it waits, there is a good copy in the inbox.
    fn note_bad(&mut self, file: &RemoteFile) {
        if self.notes.packs.get(&file.name).is_some_and(|n| !n.waiting) {
            self.notes.packs.remove(&file.name);
        }
        let tries = self.notes.bad.get(&file.name).map_or(0, |b| b.tries) + 1;
        let hours = 1_i64 << tries.min(7);
        self.notes.bad.insert(
            file.name.clone(),
            BadNote {
                size: file.size,
                tries,
                after: self.store.now() + hours * 60 * 60 * 1000,
                keys: self.ring.keys().count(),
            },
        );
    }

    /// Give every computer and the recovery kit all vault keys, and make a new key when somebody
    /// who was removed knows the current one.
    fn share_keys(&mut self) -> Result<(), SyncError> {
        if self.store.state().membership.needs_new_epoch() {
            self.send_notice()?;
            let key = VaultKey::generate();
            let id = key.id().clone();
            let membership = self.store.state().membership.clone();
            let holders = membership.holders();
            self.ring.add(key, &holders)?;
            self.upload_keys()?;
            self.store.write(|w| {
                // Another program on this computer may have done the same a moment ago.
                if w.store().state().membership.needs_new_epoch() {
                    w.add(Action::Epoch {
                        key: id,
                        holders: holders.keys().cloned().collect(),
                    })?;
                }
                Ok::<_, StoreError>(())
            })?;
        }
        let membership = self.store.state().membership.clone();
        let mut given = Vec::new();
        for epoch in &membership.epochs {
            let without = membership.without_key(epoch);
            let Some(key) = self.ring.get(&epoch.key).filter(|_| !without.is_empty()) else {
                continue;
            };
            for (id, holder) in &without {
                self.ring
                    .store_wrapped(&epoch.key, id, &key.wrap(holder)?)?;
            }
            given.push((epoch.key.clone(), without.into_keys().collect()));
        }
        self.upload_keys()?;
        if !given.is_empty() {
            self.store.write(|w| {
                for (key, holders) in given {
                    w.add(Action::Epoch { key, holders })?;
                }
                Ok::<_, StoreError>(())
            })?;
        }
        Ok(())
    }

    /// Let a removed computer, or whoever has a replaced recovery kit, find out what happened:
    /// send the changes up to that point while the old key is still in use. No contents.
    fn send_notice(&mut self) -> Result<(), SyncError> {
        let me = self.store.me().clone();
        let own = self.store.entries().filter(|e| e.op.dev == me);
        let last = own
            .filter(|e| {
                matches!(
                    e.op.action,
                    Action::DeviceRemove { .. } | Action::RecoverySet { .. }
                )
            })
            .map(|e| e.op.seq)
            .max()
            .unwrap_or(0);
        let ops: Vec<_> = (1..=last)
            .filter(|n| !self.notes.packs.values().any(|note| note.has(&me, *n)))
            .map(|n| (me.clone(), n))
            .collect();
        self.report.sent += ops.len();
        self.send(ops, Vec::new())?;
        Ok(())
    }

    /// Put wrapped keys into the storage that are not there, for example in a new storage, and
    /// delete those of computers and recovery kits that no longer count.
    fn upload_keys(&mut self) -> Result<(), SyncError> {
        let there: HashSet<String> = self
            .remote
            .list(KEYS)?
            .into_iter()
            .map(|f| f.name)
            .collect();
        let membership = self.store.state().membership.clone();
        let gone = membership.gone();
        for name in &there {
            let holder = parse_wrapped_name(name.strip_prefix(KEYS).unwrap_or_default());
            if holder.is_some_and(|(_, holder)| gone.contains(&holder)) {
                self.remote.delete(name)?;
            }
        }
        for key in self.ring.keys() {
            for (id, holder) in membership.holders() {
                let name = format!("{KEYS}{}", wrapped_name(key.id(), &id));
                if there.contains(&name) {
                    continue;
                }
                let data = match self.ring.wrapped(key.id(), &id)? {
                    Some(data) => data,
                    None => {
                        let data = key.wrap(holder)?;
                        self.ring.store_wrapped(key.id(), &id, &data)?;
                        data
                    }
                };
                match self.remote.put_new(&name, &data) {
                    Ok(()) | Err(RemoteError::AlreadyExists(_)) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }

    /// Put everything into the storage that is not there yet.
    fn push(&mut self) -> Result<(), SyncError> {
        let there: HashSet<&String> = self.notes.packs.values().flat_map(|n| &n.blobs).collect();
        let mut contents = self.store.contents();
        contents.retain(|digest| !there.contains(&mark(digest)));
        let mut wanted = Vec::new();
        for (device, height) in self.store.heights() {
            for number in 1..=height {
                let missing = !self
                    .notes
                    .packs
                    .values()
                    .any(|note| note.has(&device, number));
                if missing {
                    wanted.push((device.clone(), number));
                }
            }
        }
        if wanted.is_empty() && contents.is_empty() {
            return Ok(());
        }
        if self.ring.current(&self.store.state().membership).is_none() {
            self.report.no_key = true;
            return Ok(());
        }
        let count = wanted.len();
        self.send(wanted, contents)?;
        self.report.sent += count;
        Ok(())
    }

    /// Write packs with these changes and contents. Returns whether all contents could be read. The
    /// others are sent when they can be read again.
    fn send(
        &mut self,
        ops: Vec<(DeviceId, u64)>,
        contents: Vec<Digest>,
    ) -> Result<bool, SyncError> {
        let mut pack = Pack::default();
        let mut size = 0;
        let mut is_complete = true;
        // Contents first: whoever reads a change finds its content already there.
        for digest in contents {
            let Ok(Some(blob)) = self.store.blobs().get(&digest) else {
                is_complete = false;
                continue;
            };
            size += blob.data.len() * 4 / 3 + 200;
            pack.blobs.insert(digest, blob);
            if size > FULL {
                self.send_pack(std::mem::take(&mut pack))?;
                size = 0;
            }
        }
        for (device, number) in ops {
            if let Some(signed) = self.store.signed_after(&device, number - 1).first() {
                size += signed.op.len() + 300;
                pack.ops.push(Signed::clone(signed));
                if size > FULL {
                    self.send_pack(std::mem::take(&mut pack))?;
                    size = 0;
                }
            }
        }
        if !pack.is_empty() {
            self.send_pack(pack)?;
        }
        Ok(is_complete)
    }

    fn send_pack(&mut self, pack: Pack) -> Result<(), SyncError> {
        let Some(key) = self.ring.current(&self.store.state().membership) else {
            self.report.no_key = true;
            return Ok(());
        };
        let data = pack.seal(self.store.vault(), key)?;
        let name = format!("{PACKS}{}.age", hex(&random_bytes::<16>()));
        self.remote.put_new(&name, &data)?;
        let note = PackNote::of(&pack, data.len() as u64, true);
        self.notes.packs.insert(name, note);
        self.save_notes()
    }

    /// Remove erased contents from the storage: write the packs that have them again without
    /// them, then delete the old ones.
    fn erase(&mut self) -> Result<(), SyncError> {
        let now = self.store.now();
        let me = self.store.me().clone();
        let mut mine = HashSet::new();
        for entry in self.store.entries() {
            if let Action::Forget { blobs, .. } = &entry.op.action
                && (entry.op.dev == me || now - entry.op.at > ERASE_FOR_OTHERS_MS)
            {
                mine.extend(blobs.iter().map(mark));
            }
        }
        // Edits of an erased item that arrived later.
        let state = self.store.state();
        for item in state.items.values().filter(|i| i.forgotten) {
            let late = item.versions.iter().filter(|v| v.dev == me);
            mine.extend(late.filter_map(|v| v.body.as_ref()).map(mark));
        }
        let packs: Vec<String> = self
            .notes
            .packs
            .iter()
            .filter(|(_, note)| !note.waiting && note.blobs.iter().any(|b| mine.contains(b)))
            .map(|(name, _)| name.clone())
            .collect();
        for name in packs {
            let data = match self.remote.get(&name, MAX_SEALED) {
                Ok(data) => data,
                Err(RemoteError::NotFound(_)) => {
                    self.notes.packs.remove(&name);
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let Ok(mut pack) = Pack::open(self.store.vault(), self.ring.keys(), &data) else {
                continue;
            };
            let erased = &self.store.state().erased;
            let mut gone: HashSet<Digest> = pack
                .blobs
                .keys()
                .filter(|digest| erased.contains(*digest))
                .cloned()
                .collect();
            for digest in gone.clone() {
                let body = pack.blobs.get(&digest);
                if let Some(body) = body.and_then(|b| serde_json::from_slice::<Body>(&b.data).ok())
                {
                    gone.extend(body.files.into_values().map(|f| f.blob));
                }
            }
            pack.blobs.retain(|digest, _| !gone.contains(digest));
            if self.ring.current(&self.store.state().membership).is_none() {
                self.report.no_key = true;
                return Ok(());
            }
            if !pack.is_empty() {
                self.send_pack(pack)?;
            }
            self.remote.delete(&name)?;
            self.notes.packs.remove(&name);
            self.save_notes()?;
        }
        Ok(())
    }

    /// Many small files are slow to list and to fetch, so merge this computer's own ones.
    fn merge_small(&mut self) -> Result<(), SyncError> {
        let small: Vec<String> = self
            .notes
            .packs
            .iter()
            .filter(|(_, note)| note.mine && !note.waiting && note.size < SMALL_PACK)
            .map(|(name, _)| name.clone())
            .collect();
        if small.len() < MANY_PACKS || self.report.no_key {
            return Ok(());
        }
        let mut ops: BTreeSet<(DeviceId, u64)> = BTreeSet::new();
        let mut marks: HashSet<String> = HashSet::new();
        for note in small.iter().filter_map(|name| self.notes.packs.get(name)) {
            for (device, ranges) in &note.ops {
                for (first, last) in ranges {
                    ops.extend((*first..=*last).map(|n| (device.clone(), n)));
                }
            }
            marks.extend(note.blobs.iter().cloned());
        }
        let mut contents = self.store.contents();
        contents.retain(|digest| marks.contains(&mark(digest)));
        if !self.send(ops.into_iter().collect(), contents)? {
            // Something is damaged here, and these packs have a good copy of it. The next run gets
            // it from there.
            return Ok(());
        }
        for name in small {
            self.remote.delete(&name)?;
            self.notes.packs.remove(&name);
        }
        self.save_notes()
    }
}

fn notes_file(store: &Store) -> PathBuf {
    store.dir().join("vault").join("remote.json")
}

/// Random id of this storage, if [`sync`] was used with it last and it has this brain.
pub(crate) fn checked_storage(
    store: &Store,
    remote: &dyn Remote,
) -> Result<Option<String>, RemoteError> {
    let marker = match read_marker(remote) {
        Ok(Some(marker)) => marker,
        Err(SyncError::Remote(e)) => return Err(e),
        _ => return Ok(None),
    };
    let notes = files::read(&notes_file(store), 1 << 30).ok().flatten();
    let notes = notes.and_then(|data| serde_json::from_slice::<Notes>(&data).ok());
    let is_same = notes.is_some_and(|n| n.checked && n.storage == marker.id);
    Ok(is_same.then_some(marker.id))
}

/// How large a file can be, as far as the storage says. Zero means that it does not say it.
fn claimed_size(file: &RemoteFile) -> u64 {
    match file.size {
        0 => MAX_SEALED,
        size => size.min(MAX_SEALED),
    }
}

/// Fetch several files at the same time, each with the largest size that is allowed. The results
/// are in the order of the names.
fn fetch(remote: &dyn Remote, names: &[(&str, u64)]) -> Vec<Result<Vec<u8>, RemoteError>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(HashMap::new());
    std::thread::scope(|scope| {
        for _ in 0..names.len().min(6) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((name, max)) = names.get(i) else {
                        break;
                    };
                    let result = remote.get(name, *max);
                    results
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(i, result);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    (0..names.len())
        .map(|i| {
            results
                .remove(&i)
                .unwrap_or_else(|| Err(RemoteError::Other("a file was not read".into())))
        })
        .collect()
}
