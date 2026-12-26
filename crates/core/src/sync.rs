//! Keeps this computer and the encrypted copy in the storage up to date.
//!
//! The storage is not trusted. It only ever gets encrypted files with random names, and nothing
//! it returns is used before the encryption, the signatures and the order of the changes were
//! checked. Files are never changed in place.
//!
//! Everything here can stop at any point, for example when the network fails. The next run
//! continues, and doing something twice is harmless.
//!
//! What the storage loses or damages comes back: every run compares the list of its files with what
//! was sent and read. A pack that is gone, or that can't be opened any more, no longer counts, so
//! whoever has the changes and contents that were in it sends them again.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::files;
use crate::ids::{DeviceId, Digest, KeyId, OpId, hex, random_bytes};
use crate::keys::{KeyError, VaultKey};
use crate::op::{Action, FORMAT, Signed, SignedGenesis};
use crate::pack::{FULL, MAX_SEALED, Pack, PackError, open_with};
use crate::remote::{Remote, RemoteError, RemoteFile};
use crate::ring::{MAX_WRAPPED, Ring, RingError, parse_wrapped_name, wrapped_name};
use crate::state::Membership;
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
const MINUTE_MS: i64 = 60 * 1000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
/// Another computer only finishes erasing in the storage if the one that started it did not.
const ERASE_FOR_OTHERS_MS: i64 = 24 * HOUR_MS;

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
    /// Somebody was removed while this run was going on, so there is no key yet that is safe to
    /// send changes with. The next run makes one.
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
    /// Wrapped keys that look as they should, with the sizes that they had in the list.
    #[serde(default)]
    keys: BTreeMap<String, u64>,
    /// Wrapped keys for this computer that it can't open.
    #[serde(default)]
    bad_keys: BTreeMap<String, BadNote>,
    /// Computers whose changes were not complete in the last run that read something.
    #[serde(default)]
    missing: BTreeSet<DeviceId>,
    /// Somebody uses a copy of this computer's files, and the changes of the copy came first. Its
    /// own ones have the same numbers, so nobody could use them.
    #[serde(default)]
    is_twin: bool,
}

/// A pack that was read or sent.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PackNote {
    size: u64,
    /// The size in the list of files, which can be zero if the storage does not say it. With
    /// another one, it is not the same file any more.
    listed: u64,
    /// The vault key that opens it.
    key: KeyId,
    /// The changes and contents in it, see [`mark`] and [`mark_of_change`].
    holds: BTreeSet<String>,
    /// This computer sent it.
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

/// A file that can't be used.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct BadNote {
    listed: u64,
    tries: u32,
    /// Try again after this time.
    after: i64,
    /// Number of keys this computer had. With a new key it is worth another try.
    #[serde(default)]
    keys: usize,
    /// What was known about it while it could still be opened.
    #[serde(default)]
    was: Option<PackNote>,
}

impl BadNote {
    /// Wait twice as long after each try.
    fn next(last: Option<&Self>, listed: u64, now: i64, wait: i64) -> Self {
        let tries = last.map_or(0, |bad| bad.tries).saturating_add(1);
        Self {
            listed,
            tries,
            after: now + (wait << tries.min(7)),
            keys: 0,
            was: None,
        }
    }

    fn is_due(&self, listed: u64, now: i64) -> bool {
        // Somebody may have set the clock back by years.
        let is_soon = self.after - now < 200 * HOUR_MS;
        self.listed != listed || self.after <= now || !is_soon
    }
}

/// Length of the marks, enough to recognize everything.
const MARK: usize = 24;

/// Enough of a hash to recognize a content.
fn mark(digest: &Digest) -> &str {
    &digest.as_str()[..MARK]
}

/// The same for a change with its signature. Somebody could send a copy of a change with a wrong
/// signature. The id does not show the difference, and it must not look as if the change was sent.
fn mark_of_change(id: &OpId, signed: &Signed) -> String {
    let both = OpId::of(format!("{id} {}", signed.sig).as_bytes());
    both.as_str()[..MARK].to_owned()
}

impl PackNote {
    fn of(pack: &Pack, key: KeyId, size: u64, listed: u64) -> Self {
        let changes = pack.ops.iter().map(|s| mark_of_change(&s.id(), s));
        let contents = pack.blobs.keys().map(|digest| mark(digest).to_owned());
        Self {
            size,
            listed,
            key,
            holds: changes.chain(contents).collect(),
            mine: false,
            waiting: false,
            cut: BTreeMap::new(),
        }
    }
}

/// A pack from the storage.
struct Fetched {
    name: String,
    data: Vec<u8>,
    pack: Pack,
    note: PackNote,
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
        if run.push(&BTreeSet::new())? {
            run.tidy_up()?;
        }
    } else {
        let me = run.store.me();
        run.report.removed = run.store.state().membership.members.contains_key(me);
    }
    run.report.unreadable = run.notes.bad.len();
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
    /// Names of the wrapped keys in the storage, with their sizes.
    keys: BTreeMap<String, u64>,
    report: Report,
}

impl<'a> Run<'a> {
    fn start(
        store: &'a mut Store,
        ring: &'a mut Ring,
        remote: &'a dyn Remote,
        may_write: bool,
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
            keys: BTreeMap::new(),
            report: Report::default(),
        };
        let storage = run.find_storage(may_write)?;
        if run.notes.storage != storage {
            run.notes = Notes {
                storage,
                ..Notes::default()
            };
        }
        run.fetch_keys()?;
        run.check_brain(may_write)?;
        Ok(run)
    }

    /// The random id of the storage. If its marker is missing or damaged, write a new one.
    fn find_storage(&self, may_write: bool) -> Result<String, SyncError> {
        let is_damaged = match read_marker(self.remote) {
            Ok(Some(marker)) => return Ok(marker.id),
            Ok(None) => false,
            Err(SyncError::Incomplete) => true,
            Err(e) => return Err(e),
        };
        let packs = self.remote.list(PACKS)?;
        let is_known = |file: &RemoteFile| {
            let note = self.notes.packs.get(&file.name);
            note.is_some_and(|note| note.listed == file.size)
        };
        let is_same = self.notes.checked && packs.iter().any(is_known);
        let is_new = !is_damaged && packs.is_empty() && self.remote.list(KEYS)?.is_empty();
        if !may_write || !(is_same || is_new) {
            // A cloud drive that has not finished its own work yet, or somebody deleted the marker.
            // Writing now could mix two brains.
            return Err(SyncError::Incomplete);
        }
        let marker = Marker {
            mytopus: FORMAT,
            id: match is_same {
                true => self.notes.storage.clone(),
                false => hex(&random_bytes::<16>()),
            },
        };
        if is_damaged {
            self.remote.delete(MARKER)?;
        }
        let data = serde_json::to_vec(&marker).expect("the marker is valid JSON");
        match self.remote.put_new(MARKER, &data) {
            Ok(()) => Ok(marker.id),
            // Another computer was faster.
            Err(RemoteError::AlreadyExists(_)) => {
                let marker = read_marker(self.remote)?.ok_or(SyncError::Incomplete)?;
                Ok(marker.id)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Make sure the storage has this brain and not another one. Without its first record, neither
    /// a new computer nor the recovery kit gets in. So look at it in every run, and write it again
    /// if it is lost or damaged.
    fn check_brain(&mut self, may_write: bool) -> Result<(), SyncError> {
        let was_right = self.notes.checked;
        if was_right && !(may_write && self.is_member()) {
            return Ok(());
        }
        // Every computer has the first key, also one that still waits for the newest one.
        let first = self.ring.get(&self.store.genesis().key);
        let result = read_brain(self.remote, first.into_iter().chain(self.ring.keys()));
        match (result, first) {
            (Ok(genesis), _) if genesis.id() == *self.store.vault() => {}
            (Err(SyncError::Incomplete), Some(first))
                if !was_right && may_write && self.remote.list(PACKS)?.is_empty() =>
            {
                self.write_brain(first)?;
            }
            (Ok(_) | Err(SyncError::Incomplete | SyncError::OtherBrain), Some(first))
                if was_right =>
            {
                self.remote.delete(BRAIN)?;
                self.write_brain(first)?;
            }
            (Err(SyncError::Incomplete | SyncError::OtherBrain), None) if was_right => {}
            (Ok(_), _) => return Err(SyncError::OtherBrain),
            (Err(e), _) => return Err(e),
        }
        if !was_right {
            self.notes.checked = true;
            self.save_notes()?;
        }
        Ok(())
    }

    fn write_brain(&self, key: &VaultKey) -> Result<(), SyncError> {
        let genesis = serde_json::to_vec(self.store.signed_genesis())
            .expect("the first record is valid JSON");
        match self.remote.put_new(BRAIN, &key.seal(&genesis)?) {
            Ok(()) => Ok(()),
            Err(RemoteError::AlreadyExists(_)) => Err(SyncError::Incomplete),
            Err(e) => Err(e.into()),
        }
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
        let listed = self.remote.list(KEYS)?.into_iter();
        self.keys = listed
            .filter_map(|file| Some((file.name.strip_prefix(KEYS)?.to_owned(), file.size)))
            .collect();
        self.notes
            .keys
            .retain(|name, _| self.keys.contains_key(name));
        let is_listed = |name: &String, _: &mut BadNote| self.keys.contains_key(name);
        self.notes.bad_keys.retain(is_listed);
        let (me, now) = (self.store.me().clone(), self.store.now());
        let (mut has_new, mut has_bad) = (false, false);
        for (name, listed) in &self.keys {
            let Some((id, holder)) = parse_wrapped_name(name) else {
                continue;
            };
            let bad = self.notes.bad_keys.get(name);
            let is_later = bad.is_some_and(|bad| !bad.is_due(*listed, now));
            if holder != me || is_later || self.ring.get(&id).is_some() {
                continue;
            }
            let file = format!("{KEYS}{name}");
            let data = match self.remote.get(&file, MAX_WRAPPED) {
                Ok(data) => data,
                Err(RemoteError::NotFound(_)) => continue,
                Err(RemoteError::TooLarge(_)) => Vec::new(),
                Err(e) => return Err(e.into()),
            };
            // Only keep what really is this key.
            if VaultKey::unwrap(self.store.key(), &data).is_ok_and(|key| *key.id() == id) {
                self.ring.store_wrapped(&id, &me, &data)?;
                has_new = true;
                continue;
            }
            has_bad = true;
            let bad = BadNote::next(bad, *listed, now, MINUTE_MS);
            if bad.tries > 3 {
                // It is not just on its way. Only this computer can know that it is wrong, so make
                // room for a good one from another computer.
                self.remote.delete(&file)?;
                self.notes.bad_keys.remove(name);
            } else {
                self.notes.bad_keys.insert(name.clone(), bad);
            }
        }
        if has_new {
            self.ring.refresh(&self.store.key().clone())?;
        }
        if has_bad {
            self.save_notes()?;
        }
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
        // Packs that were merged or rewritten by their owner are gone. Others were lost.
        let before = self.notes.packs.len();
        self.notes
            .packs
            .retain(|name, note| listed.contains_key(name) || note.waiting);
        let has_gone = self.notes.packs.len() < before;
        self.notes.bad.retain(|name, _| listed.contains_key(name));

        let (now, cuts) = (self.store.now(), self.store.cuts());
        let keys = self.ring.keys().count();
        let is_known = |file: &RemoteFile| {
            self.notes.packs.get(&file.name).is_some_and(|note| {
                let mut cut = note.cut.iter();
                note.listed == file.size && cut.all(|(dev, cut)| cuts.get(dev) == Some(cut))
            })
        };
        let is_later = |file: &RemoteFile| {
            let bad = self.notes.bad.get(&file.name);
            bad.is_some_and(|bad| bad.keys == keys && !bad.is_due(file.size, now))
        };
        let mut new: Vec<&RemoteFile> = listed
            .values()
            .filter(|file| !is_known(file) && !is_later(file))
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
        } else if has_gone {
            self.save_notes()?;
        }
        self.fetch_missing(&listed)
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
            let marks: HashMap<&str, &Digest> = missing.iter().map(|d| (mark(d), d)).collect();
            let mut has_read = false;
            for file in listed.values() {
                let note = self.notes.packs.get(&file.name);
                let held = note.into_iter().flat_map(|note| &note.holds);
                let wanted: Vec<&Digest> = held
                    .filter_map(|mark| marks.get(mark.as_str()).copied())
                    .filter(|digest| !self.store.blobs().has(digest))
                    .collect();
                if wanted.is_empty() {
                    continue;
                }
                has_read = true;
                let data = self.remote.get(&file.name, claimed_size(file));
                let Some(Fetched { pack, .. }) = self.open(file, data)? else {
                    continue;
                };
                if let Some(note) = self.notes.packs.get_mut(&file.name) {
                    // If the pack does not have it, whoever has it sends it again.
                    let not_there = wanted.into_iter().filter(|d| !pack.blobs.contains_key(*d));
                    for digest in not_there {
                        note.holds.remove(mark(digest));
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
            if let Some(fetched) = self.open(file, data)? {
                size += fetched.pack.size();
                packs.push(fetched);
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
    ) -> Result<Option<Fetched>, SyncError> {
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
        let opened = open_with(self.ring.keys(), &data, MAX_SEALED);
        let opened = opened.and_then(|(key, opened)| {
            let pack = Pack::read(self.store.vault(), &opened)?;
            Ok((key.id().clone(), pack))
        });
        match opened {
            Ok((key, pack)) => {
                let mut note = PackNote::of(&pack, key, data.len() as u64, file.size);
                note.mine = self.last_note(&file.name).is_some_and(|last| last.mine);
                Ok(Some(Fetched {
                    name: file.name.clone(),
                    data,
                    pack,
                    note,
                }))
            }
            Err(PackError::Newer) => Err(SyncError::Newer),
            Err(PackError::CantOpen | PackError::Damaged | PackError::OtherBrain) => {
                self.note_bad(file);
                Ok(None)
            }
        }
    }

    /// What was known about a pack when it could be opened last.
    fn last_note(&self, name: &str) -> Option<&PackNote> {
        let bad = self.notes.bad.get(name);
        let was = bad.and_then(|bad| bad.was.as_ref());
        self.notes.packs.get(name).or(was)
    }

    /// Take in opened packs together with what waited so far. Returns what waits now.
    fn take_in(
        &mut self,
        packs: Vec<Fetched>,
        mut incoming: Incoming,
    ) -> Result<Incoming, SyncError> {
        let mut read = Vec::new();
        for fetched in packs {
            let mut last: BTreeMap<DeviceId, u64> = BTreeMap::new();
            for op in fetched.pack.ops.iter().filter_map(|s| s.read().ok()) {
                let last = last.entry(op.dev).or_default();
                *last = op.seq.max(*last);
            }
            incoming.ops.extend(fetched.pack.ops);
            incoming.blobs.extend(fetched.pack.blobs);
            read.push((fetched.name, fetched.data, fetched.note, last));
        }
        let result = self.store.ingest(incoming)?;
        if result.newer {
            // Read everything again after the update.
            return Err(SyncError::Newer);
        }
        self.report.received += result.added;
        self.report.refused += result.refused;
        self.notes.is_twin |= result.forked.contains(self.store.me());
        self.report.forked.extend(result.forked);
        self.report.missing = result.missing.clone();
        self.notes.missing = result.missing;
        let left = result.left.ops.iter();
        let left: HashSet<String> = left.map(|s| mark_of_change(&s.id(), s)).collect();
        let waits = |note: &PackNote| note.holds.iter().any(|mark| left.contains(mark));
        for (name, data, mut note, last) in read {
            note.waiting = waits(&note);
            note.cut = result.cut.clone();
            note.cut
                .retain(|dev, cut| last.get(dev).is_some_and(|last| *last > *cut));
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
            if self.notes.bad.contains_key(&name) {
                // Only the copy in the inbox was good.
                self.notes.packs.remove(&name);
            } else if let Some(note) = self.notes.packs.get_mut(&name) {
                note.waiting = false;
            }
        }
        self.save_notes()?;
        Ok(result.left)
    }

    /// Remember that a pack can't be used, and don't count on it any more. If it waits, there is a
    /// good copy in the inbox.
    fn note_bad(&mut self, file: &RemoteFile) {
        let was = self.last_note(&file.name).cloned();
        if was.as_ref().is_some_and(|note| !note.waiting) {
            self.notes.packs.remove(&file.name);
        }
        let last = self.notes.bad.get(&file.name);
        let bad = BadNote {
            keys: self.ring.keys().count(),
            was,
            ..BadNote::next(last, file.size, self.store.now(), HOUR_MS)
        };
        self.notes.bad.insert(file.name.clone(), bad);
    }

    /// Give every computer and the recovery kit all vault keys. Make a new one first if somebody was
    /// removed since the last one was made.
    fn share_keys(&mut self) -> Result<(), SyncError> {
        let membership = self.store.state().membership.clone();
        if self.ring.current(&membership).is_none() {
            // A new recovery kit has to work before anybody hears that the old one is void.
            self.upload_keys()?;
            let newest = self.ring.known(&membership).last();
            if let Some(key) = newest.map(|(key, _)| key.clone()) {
                self.send_notice(&key)?;
            }
            let key = VaultKey::generate();
            let announcement = Action::Epoch {
                key: key.id().clone(),
                proof: key.proof(self.store.me()),
            };
            let own = self.store.key().public();
            self.ring.add(key, &BTreeMap::from([(own.id(), &own)]))?;
            self.store.write(|w| w.add(announcement))?;
        }
        self.upload_keys()
    }

    /// Let a removed computer, or whoever has a replaced recovery kit, find out what happened. Use
    /// the last key that they have. This sends the changes that say so, no matter who signed them,
    /// and what their authors had seen, because they can't be used without that. Nothing that came
    /// later, and no contents.
    fn send_notice(&mut self, key: &VaultKey) -> Result<(), SyncError> {
        let mut needed: BTreeMap<&DeviceId, u64> = BTreeMap::new();
        for op in self.store.entries().map(|entry| &entry.op) {
            let (Action::DeviceRemove { .. } | Action::RecoverySet { .. }) = op.action else {
                continue;
            };
            for (device, number) in op.seen.iter().chain([(&op.dev, &op.seq)]) {
                let last = needed.entry(device).or_default();
                *last = (*number).max(*last);
            }
        }
        let mut changes = self.unsent(&self.there(&BTreeSet::new()));
        changes.retain(|(device, number)| needed.get(device).is_some_and(|last| number <= last));
        self.report.sent += changes.len();
        self.send(key, changes, Vec::new())?;
        Ok(())
    }

    /// Put wrapped keys into the storage that are missing or damaged there, and delete those of
    /// computers and recovery kits that no longer count.
    ///
    /// Only for keys whose announcement is here. With it came everything that the maker of the key
    /// knew. So a computer that has not heard yet that another one was removed can't give it the
    /// key that was made because of that.
    fn upload_keys(&mut self) -> Result<(), SyncError> {
        let membership = self.store.state().membership.clone();
        self.upload_lost_keys(&membership)?;
        // Last, so that there is always a recovery kit that works.
        let gone = membership.gone();
        for name in self.keys.keys().cloned().collect::<Vec<_>>() {
            if parse_wrapped_name(&name).is_some_and(|(_, holder)| gone.contains(&holder)) {
                self.remote.delete(&format!("{KEYS}{name}"))?;
                self.keys.remove(&name);
            }
        }
        Ok(())
    }

    fn upload_lost_keys(&mut self, membership: &Membership) -> Result<(), SyncError> {
        let holders = membership.holders();
        let mut lost = Vec::new();
        let mut unsure = Vec::new();
        for (key, _) in self.ring.known(membership) {
            for (id, holder) in &holders {
                let name = wrapped_name(key.id(), id);
                let listed = self.keys.get(&name).copied();
                let file = format!("{KEYS}{name}");
                match listed {
                    None => lost.push((name, file, key, id, *holder)),
                    Some(size) if self.notes.keys.get(&name) == Some(&size) => {}
                    Some(_) => unsure.push((name, file, key, id, *holder)),
                }
            }
        }
        if lost.is_empty() && unsure.is_empty() {
            return Ok(());
        }
        let wanted = unsure
            .iter()
            .map(|(_, file, ..)| (file.as_str(), MAX_WRAPPED));
        let results = fetch(self.remote, &wanted.collect::<Vec<_>>());
        for (wrapped, data) in unsure.into_iter().zip(results) {
            let (name, file, key, ..) = &wrapped;
            let is_good = match data {
                Ok(data) => key.may_be_in(&data),
                Err(RemoteError::NotFound(_) | RemoteError::TooLarge(_)) => false,
                Err(e) => return Err(e.into()),
            };
            if let Some(size) = self.keys.get(name).filter(|_| is_good) {
                self.notes.keys.insert(name.clone(), *size);
            } else {
                self.remote.delete(file)?;
                lost.push(wrapped);
            }
        }
        for (name, file, key, id, holder) in lost {
            let own = self.ring.wrapped(key.id(), id)?;
            let data = match own.filter(|data| key.may_be_in(data)) {
                Some(data) => data,
                None => {
                    let data = key.wrap(holder)?;
                    self.ring.store_wrapped(key.id(), id, &data)?;
                    data
                }
            };
            match self.remote.put_new(&file, &data) {
                Ok(()) => {
                    self.keys.insert(name.clone(), data.len() as u64);
                    self.notes.keys.insert(name, data.len() as u64);
                }
                // Another computer was faster. The next run looks at its file.
                Err(RemoteError::AlreadyExists(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.save_notes()
    }

    /// Marks of everything that is in packs for all computers, apart from the packs in `without`.
    /// Only the keys of the brain are for everybody. With another one, a stolen computer could make
    /// a pack that nobody else can open.
    fn there(&self, without: &BTreeSet<String>) -> HashSet<&str> {
        let known = self.ring.known(&self.store.state().membership);
        let keys: HashSet<&KeyId> = known.map(|(key, _)| key.id()).collect();
        let packs = self.notes.packs.iter();
        packs
            .filter(|(name, note)| keys.contains(&note.key) && !without.contains(*name))
            .flat_map(|(_, note)| note.holds.iter().map(String::as_str))
            .collect()
    }

    /// The changes that are not `there`.
    fn unsent(&self, there: &HashSet<&str>) -> Vec<(DeviceId, u64)> {
        let mut changes = Vec::new();
        for entry in self.store.entries() {
            let (device, number) = (&entry.op.dev, entry.op.seq);
            if self.notes.is_twin && device == self.store.me() {
                continue;
            }
            let signed = self.store.signed_after(device, number - 1).first();
            if signed.is_some_and(|s| !there.contains(mark_of_change(&entry.id, s).as_str())) {
                changes.push((device.clone(), number));
            }
        }
        changes
    }

    /// Put everything into the storage that is not there yet, or only in the packs in `without`.
    /// Returns whether these packs are of no use any more.
    fn push(&mut self, without: &BTreeSet<String>) -> Result<bool, SyncError> {
        let there = self.there(without);
        let changes = self.unsent(&there);
        let blobs = self.store.blobs();
        let mut contents = self.store.contents();
        contents.retain(|digest| !there.contains(mark(digest)));
        let (contents, lost): (Vec<_>, Vec<_>) = contents.into_iter().partition(|d| blobs.has(d));
        // A pack can have the only good copy of a content that is damaged here.
        let old = without.iter().filter_map(|name| self.last_note(name));
        let is_needed = old
            .flat_map(|note| &note.holds)
            .any(|held| lost.iter().any(|digest| mark(digest) == held));
        if is_needed {
            return Ok(false);
        }
        if changes.is_empty() && contents.is_empty() {
            return Ok(true);
        }
        let Some(key) = self.current_key() else {
            self.report.no_key = true;
            return Ok(false);
        };
        if without.is_empty() {
            self.report.sent += changes.len();
        }
        self.send(&key, changes, contents)
    }

    /// The key for new files.
    fn current_key(&self) -> Option<VaultKey> {
        let key = self.ring.current(&self.store.state().membership);
        key.cloned()
    }

    /// Write packs with these changes and contents. Returns whether all contents could be read. The
    /// others are sent when they can be read again.
    fn send(
        &mut self,
        key: &VaultKey,
        changes: Vec<(DeviceId, u64)>,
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
                self.send_pack(key, std::mem::take(&mut pack))?;
                size = 0;
            }
        }
        for (device, number) in changes {
            if let Some(signed) = self.store.signed_after(&device, number - 1).first() {
                size += signed.op.len() + 300;
                pack.ops.push(Signed::clone(signed));
                if size > FULL {
                    self.send_pack(key, std::mem::take(&mut pack))?;
                    size = 0;
                }
            }
        }
        if !pack.is_empty() {
            self.send_pack(key, pack)?;
        }
        Ok(is_complete)
    }

    fn send_pack(&mut self, key: &VaultKey, pack: Pack) -> Result<(), SyncError> {
        let data = pack.seal(self.store.vault(), key)?;
        let name = format!("{PACKS}{}.age", hex(&random_bytes::<16>()));
        self.remote.put_new(&name, &data)?;
        let size = data.len() as u64;
        let note = PackNote {
            mine: true,
            ..PackNote::of(&pack, key.id().clone(), size, size)
        };
        self.notes.packs.insert(name, note);
        self.save_notes()
    }

    /// Send again what is only in these packs, then delete them.
    fn replace(&mut self, packs: &BTreeSet<String>) -> Result<(), SyncError> {
        if packs.is_empty() || !self.push(packs)? {
            return Ok(());
        }
        for name in packs {
            self.remote.delete(name)?;
            self.notes.packs.remove(name);
            self.notes.bad.remove(name);
        }
        self.save_notes()
    }

    /// Remove erased contents from the storage: replace the packs that have them.
    fn erase(&mut self) -> Result<(), SyncError> {
        let now = self.store.now();
        let me = self.store.me().clone();
        let mut erased = HashSet::new();
        for entry in self.store.entries() {
            if let Action::Forget { blobs, .. } = &entry.op.action
                && (entry.op.dev == me || now - entry.op.at > ERASE_FOR_OTHERS_MS)
            {
                erased.extend(blobs.iter().map(mark));
            }
        }
        // Edits of an erased item that arrived later.
        let state = self.store.state();
        for item in state.items.values().filter(|i| i.forgotten) {
            let late = item.versions.iter().filter(|v| v.dev == me);
            erased.extend(late.filter_map(|v| v.body.as_ref()).map(mark));
        }
        let names = self.notes.packs.keys().chain(self.notes.bad.keys());
        let has_erased = |name: &&String| {
            let note = self.last_note(name).filter(|note| !note.waiting);
            note.is_some_and(|note| note.holds.iter().any(|m| erased.contains(m.as_str())))
        };
        let packs = names.filter(has_erased).cloned().collect();
        self.replace(&packs)
    }

    /// Delete packs of this computer that were damaged in the storage, and merge its small ones,
    /// because many small files are slow to list and to fetch.
    fn tidy_up(&mut self) -> Result<(), SyncError> {
        let is_mine = |bad: &BadNote| bad.was.as_ref().is_some_and(|note| note.mine);
        let damaged = self.notes.bad.iter().filter(|(_, bad)| is_mine(bad));
        for name in damaged.map(|(name, _)| name.clone()).collect::<Vec<_>>() {
            self.replace(&BTreeSet::from([name]))?;
        }
        // Packs with an older key stay as they are. One of them tells a removed computer what
        // happened, and it could not read that any more.
        let current = self.current_key();
        let is_small = |note: &PackNote| {
            let is_current = current.as_ref().is_some_and(|key| *key.id() == note.key);
            note.mine && !note.waiting && note.size < SMALL_PACK && is_current
        };
        let packs = self.notes.packs.iter();
        let small: BTreeSet<String> = packs
            .filter(|(_, note)| is_small(note))
            .map(|(name, _)| name.clone())
            .collect();
        if small.len() < MANY_PACKS {
            return Ok(());
        }
        self.replace(&small)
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
