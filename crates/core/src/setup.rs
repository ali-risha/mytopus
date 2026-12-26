//! Making a brain on this computer, opening it, and getting it back with the recovery kit.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::chats::ChatError;
use crate::files;
use crate::graph::MAX_ENDS;
use crate::ids::{DeviceId, KeyId, VaultId, hex, random_bytes};
use crate::keychain::{Keychain, KeychainError};
use crate::keys::{SecretKey, VaultKey};
use crate::names::is_invisible;
use crate::op::{Action, FORMAT, Heads, SignedGenesis, recovery_proof};
use crate::remote::Remote;
use crate::ring::{Ring, RingError, parse_wrapped_name};
use crate::store::{Store, StoreError, now_ms};
use crate::sync::{
    Place, Report, SyncError, has_keys, look, pull, read_brain, sync_quietly, wrapped_for,
};

/// Longest name of a computer, in characters.
const MAX_NAME: usize = 60;
/// How often to look for the rest of what a recovery kit needs, and how long to wait in between.
const LOOKS: usize = 5;
const NEXT_LOOK: Duration = Duration::from_millis(500);

#[derive(Debug, Error)]
pub enum SetupError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Keychain(#[from] KeychainError),
    #[error(transparent)]
    Sync(#[from] SyncError),
    #[error(transparent)]
    Chats(#[from] ChatError),
    #[error("A key can't be stored: {0}")]
    Ring(#[from] RingError),
    #[error("A file of the brain can't be used: {0}")]
    Io(#[from] io::Error),
    #[error("The key of this computer is missing.")]
    KeyMissing,
    #[error("There is no brain in this place.")]
    NoBrain,
    #[error("This recovery kit does not fit the brain in this place.")]
    WrongKit,
    #[error("The copy in this place has changed since you looked at it.")]
    Changed,
    #[error("This computer was not let in.")]
    NotLetIn,
}

/// A brain that is ready to use.
pub struct Opened {
    pub store: Store,
    pub ring: Ring,
}

/// Says under which name the keychain has the key of this computer.
#[derive(Serialize, Deserialize)]
struct DeviceFile {
    mytopus: u32,
    secret: String,
}

fn device_file(home: &Path) -> PathBuf {
    home.join("device.json")
}

fn keys_dir(home: &Path) -> PathBuf {
    home.join("vault").join("keys")
}

/// Names of computers are shown on other computers, in the middle of a sentence and in quotation
/// marks. So keep them short and in one line, and don't let them look like the text around them.
pub fn clean_computer_name(name: &str) -> String {
    let is_fine = |c: &char| {
        let is_mark = matches!(c, '"' | '\u{ab}' | '\u{bb}' | '\u{201c}'..='\u{201f}');
        !c.is_control() && !is_mark && !is_invisible(*c)
    };
    let name: String = name
        .chars()
        .filter(|c| c.is_whitespace() || is_fine(c))
        .collect();
    let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = line.chars().take(MAX_NAME).collect();
    match short.trim_end() {
        "" => "Computer".into(),
        name => name.into(),
    }
}

/// Put a new key into the keychain and make sure it can be read again.
fn keep_key(home: &Path, keychain: &dyn Keychain, key: &SecretKey) -> Result<(), SetupError> {
    let secret = format!("computer-key-{}", hex(&random_bytes::<8>()));
    keychain.set(&secret, key.expose_text())?;
    let read = keychain.get(&secret)?;
    if read.is_none_or(|text| text.as_str() != key.expose_text()) {
        return Err(KeychainError::Unavailable("it did not keep the key".into()).into());
    }
    let file = DeviceFile {
        mytopus: FORMAT,
        secret,
    };
    let text = serde_json::to_vec(&file).expect("the file is valid JSON");
    Ok(files::replace(&device_file(home), &text)?)
}

/// Take back a set-up that was not finished. Never call this for a brain that somebody uses.
pub fn clean_up(home: &Path, keychain: &dyn Keychain) {
    // Best effort: what is left over is encrypted or empty, and a new try does not need it.
    let _ = fs::remove_dir_all(home.join("vault"));
    if let Ok(Some(data)) = files::read(&device_file(home), 4096)
        && let Ok(file) = serde_json::from_slice::<DeviceFile>(&data)
    {
        let _ = keychain.delete(&file.secret);
    }
    let _ = files::remove(&device_file(home));
}

/// Make a new brain. Returns it with the recovery kit, which is not stored anywhere.
pub fn create(
    home: &Path,
    keychain: &dyn Keychain,
    computer: &str,
) -> Result<(Opened, SecretKey), SetupError> {
    if Store::exists(home) {
        return Err(StoreError::Exists.into());
    }
    let key = SecretKey::generate();
    let kit = SecretKey::generate();
    let vault_key = VaultKey::generate();
    let name = clean_computer_name(computer);
    let genesis = SignedGenesis::new(&key, &name, &kit, vault_key.id(), now_ms());
    keep_key(home, keychain, &key)?;
    let mut ring = Ring::open(&keys_dir(home), &key)?;
    let holders = [key.public(), kit.public()];
    let holders = BTreeMap::from([
        (holders[0].id(), &holders[0]),
        (holders[1].id(), &holders[1]),
    ]);
    ring.add(vault_key, &holders)?;
    // Last, because this is what makes the brain exist.
    let store = Store::create(home, key, &genesis)?;
    Ok((Opened { store, ring }, kit))
}

/// Open the brain of this computer.
pub fn open(home: &Path, keychain: &dyn Keychain) -> Result<Opened, SetupError> {
    if !Store::exists(home) {
        return Err(StoreError::Missing.into());
    }
    let file: DeviceFile = files::read(&device_file(home), 4096)?
        .and_then(|data| serde_json::from_slice(&data).ok())
        .ok_or(SetupError::KeyMissing)?;
    let text = keychain.get(&file.secret)?.ok_or(SetupError::KeyMissing)?;
    let key = SecretKey::from_text(&text).map_err(|_| SetupError::KeyMissing)?;
    let ring = Ring::open(&keys_dir(home), &key)?;
    let store = Store::open(home, key)?;
    Ok(Opened { store, ring })
}

/// The vault keys that this recovery kit opens in the storage, and the first record. `None` if
/// there is nothing for this kit.
///
/// A kit for which there is a key belongs to this brain. If that key or the first record does not
/// open, then something is missing at the moment. For example, a cloud drive is still copying these
/// files, or another computer is sending the keys of a new kit one after the other.
fn open_with_kit(
    remote: &dyn Remote,
    kit: &SecretKey,
) -> Result<Option<(Vec<VaultKey>, SignedGenesis)>, SyncError> {
    for number in 0..LOOKS {
        if number > 0 {
            thread::sleep(NEXT_LOOK);
        }
        let wrapped = wrapped_for(remote, &kit.public().id())?;
        if wrapped.is_empty() {
            return Ok(None);
        }
        let keys = wrapped.iter().filter_map(|(name, data)| {
            let (id, _) = parse_wrapped_name(name)?;
            let key = VaultKey::unwrap(kit, data).ok()?;
            (*key.id() == id).then_some(key)
        });
        let keys: Vec<VaultKey> = keys.collect();
        match read_brain(remote, keys.iter()) {
            Ok(genesis) => return Ok(Some((keys, genesis))),
            Err(SyncError::OtherBrain | SyncError::Incomplete) => {}
            Err(e) => return Err(e),
        }
    }
    Err(SyncError::Incomplete)
}

/// Get the brain back from the storage with nothing but the recovery kit. All its computers stay
/// as they are.
pub fn recover(
    home: &Path,
    keychain: &dyn Keychain,
    remote: &dyn Remote,
    kit: &SecretKey,
    computer: &str,
) -> Result<Opened, SetupError> {
    let mut recovery = Recovery::open(home, keychain, remote, kit)?;
    let result = recovery.finish(keychain, remote, computer, &BTreeSet::new());
    match (result.map(|_| ()), recovery.opened) {
        (Ok(()), Some(opened)) => Ok(opened),
        (result, _) => {
            clean_up(home, keychain);
            Err(result.err().unwrap_or(SetupError::Changed))
        }
    }
}

/// A brain that was opened with the recovery kit. This computer does not belong to it yet, and
/// nothing has changed in the storage. So the person can say first which computers are lost.
pub struct Recovery {
    home: PathBuf,
    kit: SecretKey,
    /// Nothing after a try to open it anew that did not work.
    opened: Option<Opened>,
    shown: Shown,
    /// The answers of a try that has failed. Perhaps they have arrived in the storage.
    tried: Option<Answers>,
}

/// What there was to see before the person answered.
struct Shown {
    /// The computers that belong to the brain, and the contested ones. If the person shuts out
    /// somebody, then those can be in again whom that one had shut out.
    computers: BTreeSet<DeviceId>,
    /// For every computer, the last changes that count if the person says that it is lost.
    last: BTreeMap<DeviceId, Heads>,
    missing: BTreeSet<DeviceId>,
    is_incomplete: bool,
}

#[derive(PartialEq, Eq)]
struct Answers {
    computer: String,
    gone: BTreeSet<DeviceId>,
}

impl Shown {
    fn new(store: &Store, kit: &SecretKey, report: Report) -> Self {
        let (membership, kit) = (&store.state().membership, kit.public().kit_id());
        let known = membership.members.keys();
        let is_open = |id: &&DeviceId| membership.belongs(id) || membership.is_contested(id);
        let last = |id: &DeviceId| (id.clone(), store.heads_for_removal(id, &kit));
        Self {
            computers: known.clone().filter(is_open).cloned().collect(),
            last: known.map(last).collect(),
            is_incomplete: is_incomplete(&report),
            missing: report.missing,
        }
    }
}

/// Whether there is something in the storage that can't be read, or something is not there that
/// belongs to a change.
fn is_incomplete(report: &Report) -> bool {
    report.unreadable > 0 || report.missing_contents > 0
}

/// Fails if this kit was replaced, or if the change that brings it in has not arrived yet.
fn check_kit(store: &Store, kit: &SecretKey) -> Result<(), SetupError> {
    if kit_fits(store, kit) {
        Ok(())
    } else if store.state().membership.is_out(&kit.public().kit_id()) {
        Err(SetupError::WrongKit)
    } else {
        Err(SyncError::Incomplete.into())
    }
}

impl Recovery {
    pub fn open(
        home: &Path,
        keychain: &dyn Keychain,
        remote: &dyn Remote,
        kit: &SecretKey,
    ) -> Result<Self, SetupError> {
        if Store::exists(home) {
            return Err(StoreError::Exists.into());
        }
        let Some((keys, genesis)) = open_with_kit(remote, kit)? else {
            return Err(match look(remote, None)? {
                Place::Empty => SetupError::NoBrain,
                // Not a single key has arrived yet, so nobody can say that this kit is wrong.
                _ if !has_keys(remote)? => SyncError::Incomplete.into(),
                _ => SetupError::WrongKit,
            });
        };
        let result = (|| {
            let key = SecretKey::generate();
            keep_key(home, keychain, &key)?;
            let me = key.public();
            let mut ring = Ring::open(&keys_dir(home), &key)?;
            for vault_key in keys {
                ring.add(vault_key, &BTreeMap::from([(me.id(), &me)]))?;
            }
            let mut store = Store::create(home, key, &genesis)?;
            let report = pull(&mut store, &mut ring, remote)?;
            check_kit(&store, kit)?;
            Ok(Self {
                home: home.to_owned(),
                kit: kit.clone(),
                shown: Shown::new(&store, kit, report),
                opened: Some(Opened { store, ring }),
                tried: None,
            })
        })();
        if result.is_err() {
            clean_up(home, keychain);
        }
        result
    }

    /// What was in the storage. Nothing after a [`Self::finish`] that has failed. The person has to
    /// see the computers that belong to the brain and also the contested ones, because these can be
    /// in again when another one is shut out.
    pub fn store(&self) -> Option<&Store> {
        Some(&self.opened.as_ref()?.store)
    }

    /// Computers whose changes had not arrived completely. What is missing of a computer that is
    /// shut out does not count later either.
    pub fn missing(&self) -> &BTreeSet<DeviceId> {
        &self.shown.missing
    }

    /// There were files that can't be read, because only a part of them or none of their keys has
    /// arrived, or some texts were missing. Nobody can say whose they are.
    pub fn is_incomplete(&self) -> bool {
        self.shown.is_incomplete
    }

    /// Make this computer a part of the brain. Those that are gone are shut out before anybody
    /// gets a new key, and nothing counts that they did since the person has looked.
    ///
    /// If this fails, for example because the network does, it can be done again, also with other
    /// answers. After [`SetupError::Changed`], the person has to look at everything once more.
    pub fn finish(
        &mut self,
        keychain: &dyn Keychain,
        remote: &dyn Remote,
        computer: &str,
        gone: &BTreeSet<DeviceId>,
    ) -> Result<&Store, SetupError> {
        let answers = Answers {
            computer: clean_computer_name(computer),
            gone: gone.clone(),
        };
        let mut opened = match self.opened.take() {
            Some(opened) if self.tried.as_ref().is_none_or(|last| *last == answers) => opened,
            // Nobody knows whether the other answers have arrived in the storage. They must not
            // count if they have not.
            old => {
                drop(old);
                self.open_anew(keychain, remote)?
            }
        };
        let result = self.work(&mut opened, remote, answers);
        let opened = self.opened.insert(opened);
        result.map(|()| &opened.store)
    }

    /// See what is in the storage without anything that was tried on this computer.
    fn open_anew(
        &mut self,
        keychain: &dyn Keychain,
        remote: &dyn Remote,
    ) -> Result<Opened, SetupError> {
        clean_up(&self.home, keychain);
        self.tried = None;
        let new = Self::open(&self.home, keychain, remote, &self.kit)?;
        match new.opened {
            Some(opened) if new.shown.computers == self.shown.computers => Ok(opened),
            _ => {
                clean_up(&self.home, keychain);
                Err(SetupError::Changed)
            }
        }
    }

    fn work(
        &mut self,
        Opened { store, ring }: &mut Opened,
        remote: &dyn Remote,
        answers: Answers,
    ) -> Result<(), SetupError> {
        // Something can have changed while the person was thinking.
        let report = pull(store, ring, remote)?;
        check_kit(store, &self.kit)?;
        let mut missing = report.missing.difference(&self.shown.missing);
        let is_worse = is_incomplete(&report) && !self.shown.is_incomplete;
        if is_worse || missing.any(|id| !answers.gone.contains(id)) {
            // The person has not heard of that. What is missing now could be gone for good.
            return Err(SetupError::Changed);
        }
        let me = store.key().public();
        let Answers { computer, gone } = &*self.tried.insert(answers);
        store.write(|w| {
            let membership = w.store().state().membership.clone();
            let is_open = |id: &&DeviceId| membership.belongs(id) || membership.is_contested(id);
            for id in gone.iter().filter(is_open) {
                let last = self.shown.last.get(id).cloned().unwrap_or_default();
                w.add_as(&self.kit, removal(id, last))?;
            }
            if !membership.members.contains_key(&me.id()) {
                let name = computer.clone();
                w.add_as(&self.kit, Action::DeviceAdd { key: me, name })?;
            }
            Ok::<_, StoreError>(())
        })?;
        // What a lost computer has done since then is void now, but somebody else can have added
        // one, too. The person was not asked about it, so it must not get the new key.
        let is_new = |id: &DeviceId| id != store.me() && !self.shown.computers.contains(id);
        if store.state().membership.active().any(|(id, _)| is_new(id)) {
            return Err(SetupError::Changed);
        }
        exchange(store, ring, remote)
    }
}

/// Bring this computer and the storage to the same state while the members change. Fails if the
/// storage has not heard of everything afterwards.
pub(crate) fn exchange(
    store: &mut Store,
    ring: &mut Ring,
    remote: &dyn Remote,
) -> Result<(), SetupError> {
    for _ in 0..3 {
        let report = sync_quietly(store, ring, remote)?;
        if report.busy {
            break;
        }
        if report.removed {
            return Err(StoreError::Removed.into());
        }
        // Without a key, nothing was sent. The next run makes one.
        if !report.no_key {
            return Ok(());
        }
    }
    Err(StoreError::Busy.into())
}

/// Whether this kit opens the brain in the storage, up to its newest files. It has to be the kit
/// that is valid now, see [`kit_fits`].
pub fn kit_opens(
    remote: &dyn Remote,
    kit: &SecretKey,
    vault: &VaultId,
    current: &KeyId,
) -> Result<bool, SyncError> {
    Ok(open_with_kit(remote, kit)?.is_some_and(|(keys, genesis)| {
        keys.iter().any(|key| key.id() == current) && genesis.id() == *vault
    }))
}

/// Whether this kit belongs to the brain. It does not any more once it was replaced.
pub fn kit_fits(store: &Store, kit: &SecretKey) -> bool {
    store.state().membership.belongs(&kit.public().kit_id())
}

/// Make this the recovery kit from now on. All others stop working. The next sync gives the new kit
/// all keys and makes a new vault key that the others don't know.
pub fn replace_kit(store: &mut Store, ring: &Ring, kit: &SecretKey) -> Result<(), SetupError> {
    ring.share_all(&kit.public())?;
    let proof = recovery_proof(store.vault(), kit);
    store.write(|w| {
        let store = w.store();
        let known = store.state().membership.kits.keys();
        let new = kit.public().kit_id();
        let mut old: BTreeMap<DeviceId, Heads> = BTreeMap::new();
        let mut room = MAX_ENDS;
        for id in known.filter(|id| **id != new) {
            let last = store.heads_for_removal(id, store.me());
            let last: Heads = last.into_iter().take(room).collect();
            room -= last.len();
            old.insert(id.clone(), last);
        }
        let key = kit.public();
        w.add(Action::RecoverySet { key, proof, old }).map(|_| ())
    })?;
    Ok(())
}

/// Remove a computer from the brain. What it changed so far stays. The next sync tells it, and
/// gives everybody else a new vault key. Bring this computer up to date first, because changes of
/// the removed one that have not arrived here will be ignored.
pub fn remove_computer(store: &mut Store, id: &DeviceId) -> Result<(), StoreError> {
    store.write(|w| {
        let last = w.store().heads_for_removal(id, w.store().me());
        w.add(removal(id, last)).map(|_| ())
    })
}

/// The change that removes a computer. Of what it did, only `last` and everything before that counts.
pub(crate) fn removal(id: &DeviceId, last: Heads) -> Action {
    Action::DeviceRemove {
        device: id.clone(),
        last,
    }
}

/// What came of joining a brain.
pub(crate) enum Joined {
    Yes(Box<Opened>),
    /// Not everything that is needed has arrived in the storage.
    NotYet,
    /// This computer was let in and shut out again.
    No,
}

/// Finish joining a brain after another computer said yes. That one has told which changes it knows.
/// If they are not all here, somebody could be showing this computer an earlier time, for example
/// one before a removal. Without success, nothing is left of it.
pub(crate) fn join(
    home: &Path,
    keychain: &dyn Keychain,
    remote: &dyn Remote,
    key: &SecretKey,
    genesis: &SignedGenesis,
    known: &BTreeMap<DeviceId, Heads>,
) -> Result<Joined, SetupError> {
    if Store::exists(home) {
        return Err(StoreError::Exists.into());
    }
    let result = (|| {
        keep_key(home, keychain, key)?;
        let mut ring = Ring::open(&keys_dir(home), key)?;
        let mut store = Store::create(home, key.clone(), genesis)?;
        match pull(&mut store, &mut ring, remote) {
            Ok(_) => {}
            // The keys for this computer are still on their way.
            Err(SyncError::OtherBrain | SyncError::Incomplete) => return Ok(Joined::NotYet),
            Err(e) => return Err(e.into()),
        }
        let membership = &store.state().membership;
        Ok(if membership.is_out(store.me()) {
            Joined::No
        } else if membership.belongs(store.me()) && store.has(known) {
            Joined::Yes(Box::new(Opened { store, ring }))
        } else {
            Joined::NotYet
        })
    })();
    if !matches!(result, Ok(Joined::Yes(_))) {
        clean_up(home, keychain);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_computers_look_like_names() {
        for (name, clean) in [
            ("Sam's laptop", "Sam's laptop"),
            ("  Büro\n\tPC  ", "Büro PC"),
            ("Lap\u{200b}top\u{202e}", "Laptop"),
            ("Desk” was removed. “Laptop", "Desk was removed. Laptop"),
            ("\"«»„", "Computer"),
            ("\u{7}", "Computer"),
            ("", "Computer"),
        ] {
            assert_eq!(clean_computer_name(name), clean);
        }
        let long = format!("{} x", "a".repeat(MAX_NAME - 1));
        assert_eq!(clean_computer_name(&long), "a".repeat(MAX_NAME - 1));
    }
}
