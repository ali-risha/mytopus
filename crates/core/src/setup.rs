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
use crate::graph::{MAX_ENDS, brought_in};
use crate::ids::{DeviceId, KeyId, OpId, VaultId, hex, random_bytes};
use crate::keychain::{Keychain, KeychainError};
use crate::keys::{PublicKey, SecretKey, VaultKey};
use crate::membership::{Member, Membership};
use crate::names::is_invisible;
use crate::op::{Action, FORMAT, Heads, SignedGenesis, recovery_proof};
use crate::remote::Remote;
use crate::ring::{Ring, RingError, parse_wrapped_name};
use crate::state::Entry;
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
    #[error("With these answers, not all computers that you want to keep would be in the brain.")]
    Contradiction,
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
        let Some(keys) = keys_for_kit(remote, kit)? else {
            return Ok(None);
        };
        match read_brain(remote, keys.iter()) {
            Ok(genesis) => return Ok(Some((keys, genesis))),
            Err(SyncError::OtherBrain | SyncError::Incomplete) => {}
            Err(e) => return Err(e),
        }
    }
    Err(SyncError::Incomplete)
}

/// The vault keys that this kit opens at the moment. `None` if there are none for it.
fn keys_for_kit(remote: &dyn Remote, kit: &SecretKey) -> Result<Option<Vec<VaultKey>>, SyncError> {
    let wrapped = wrapped_for(remote, &kit.public().id())?;
    let keys = wrapped.iter().filter_map(|(name, data)| {
        let (id, _) = parse_wrapped_name(name)?;
        let key = VaultKey::unwrap(kit, data).ok()?;
        (*key.id() == id).then_some(key)
    });
    let keys = keys.collect();
    Ok((!wrapped.is_empty()).then_some(keys))
}

/// Keep all vault keys that this kit opens. A computer that was shut out for a while did not get
/// those that were made in the meantime. Whoever has them would write again what needs them, but
/// perhaps they never come back. Not if this computer is still out.
pub fn keep_keys_of(
    kit: &SecretKey,
    store: &Store,
    ring: &mut Ring,
    remote: &dyn Remote,
) -> Result<(), SetupError> {
    if !store.state().membership.belongs(store.me()) {
        return Err(StoreError::Removed.into());
    }
    let keys = keys_for_kit(remote, kit)?;
    Ok(keep(ring, keys.unwrap_or_default(), &store.key().public())?)
}

fn keep(ring: &mut Ring, keys: Vec<VaultKey>, me: &PublicKey) -> Result<(), RingError> {
    for key in keys {
        if ring.get(key.id()).is_none() {
            ring.add(key, &BTreeMap::from([(me.id(), me)]))?;
        }
    }
    Ok(())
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
    let answers = Answers {
        computer: computer.into(),
        ..Answers::default()
    };
    let result = recovery.finish(keychain, remote, &answers);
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

/// What the person says in a recovery. For a computer in neither of the two sets, nothing changes:
/// if it belongs to the brain, it stays, and if it is out, it stays out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    /// The name of this new computer.
    pub computer: String,
    /// These are lost. They are shut out, and nothing counts that they did since the person looked.
    pub gone: BTreeSet<DeviceId>,
    /// These were shut out by mistake or by a thief, and have to be in again. Whoever has shut out
    /// one of them stays out for good, and nothing counts that they did from then on. That can be
    /// much if it was long ago, so show the person [`Recovery::preview`] first. It does not work
    /// against a computer that stays, or against a recovery kit that has counted. And it does not
    /// work if this kit, or a computer that stays, was only brought in by what does not count any
    /// more then.
    pub back: BTreeSet<DeviceId>,
}

/// What follows from the answers.
struct Plan {
    /// What has to be signed with the kit.
    actions: Vec<Action>,
    /// Who belongs to the brain then.
    membership: Membership,
    /// Whether the computers that were there before are in exactly if the person wants it.
    is_right: bool,
}

/// What there was to see before the person answered.
struct Shown {
    /// See [`Recovery::computers`] and [`Recovery::removed`].
    computers: BTreeSet<DeviceId>,
    removed: BTreeSet<DeviceId>,
    /// Who belonged to the brain, and which changes counted.
    membership: Membership,
    missing: BTreeSet<DeviceId>,
    is_incomplete: bool,
}

impl Shown {
    fn new(store: &Store, report: Report) -> Self {
        let membership = store.state().membership.clone();
        let is_open = |id: &DeviceId| membership.belongs(id) || membership.is_contested(id);
        // Nobody can take back what a kit has signed, or a computer that has left by itself.
        let can_be_back = |id: &DeviceId, member: &Member| {
            let mut by = member.out.iter().map(|reason| &reason.by.by);
            by.all(|by| by != id && membership.members.contains_key(by))
        };
        let (mut computers, mut removed) = (BTreeSet::new(), BTreeSet::new());
        for (id, member) in &membership.members {
            if is_open(id) {
                computers.insert(id.clone());
            } else if can_be_back(id, member) {
                removed.insert(id.clone());
            }
        }
        Self {
            computers,
            removed,
            membership,
            is_incomplete: is_incomplete(&report),
            missing: report.missing,
        }
    }

    /// Work out what to sign for these answers.
    ///
    /// The kit shuts out those that are gone, and those that have shut out somebody who stays. If
    /// that makes a removal void, somebody of whom the person has said nothing can be in again, or
    /// is still out but more counts of what they did. So the kit shuts out these, too. Of all who
    /// don't stay, nothing counts then that did not count when the person looked.
    ///
    /// Somebody can also be shut out by a computer or a kit that the person has not seen, because
    /// a thief has added it in the meantime. The kit then shuts out whoever has brought it in. That
    /// makes void what the new one did, however many there are.
    fn plan(&self, store: &Store, kit: &SecretKey, answers: &Answers) -> Plan {
        let (kit, me) = (kit.public().kit_id(), store.key().public());
        let known = self.membership.members.keys();
        let stays = |id: &DeviceId| {
            let is_in = self.membership.belongs(id) || answers.back.contains(id);
            is_in && !answers.gone.contains(id)
        };
        let staying = known.clone().filter(|id| stays(id));
        let keep: Vec<&DeviceId> = staying.clone().chain([&kit]).collect();
        // Who has brought in whom, as far as that did not count when the person looked.
        let mut sources: BTreeMap<DeviceId, Vec<&DeviceId>> = BTreeMap::new();
        for Entry { id, op } in store.entries() {
            if let Some((new, ..)) = brought_in(&op.action)
                && !self.membership.counts(id)
            {
                sources.entry(new).or_default().push(&op.dev);
            }
        }
        let mut trial = store.trial();
        let mut membership = store.state().membership.clone();
        let (mut actions, mut done) = (Vec::new(), BTreeSet::new());
        loop {
            let staying = staying.clone();
            let staying = staying.filter_map(|id| membership.members.get(id));
            let mut open: Vec<&DeviceId> = staying
                .flat_map(|member| member.out.iter().map(|reason| &reason.by.by))
                .collect();
            let mut against = BTreeSet::new();
            while let Some(id) = open.pop() {
                if against.insert(id) && !self.membership.members.contains_key(id) {
                    open.extend(sources.get(id).into_iter().flatten().copied());
                }
            }
            let is_new = |id: &OpId| membership.counts(id) && !self.membership.counts(id);
            let news = store.entries().filter(|entry| is_new(&entry.id));
            let news: BTreeSet<&DeviceId> = news.map(|entry| &entry.op.dev).collect();
            let must_go = |id: &&DeviceId| {
                let is_lost = answers.gone.contains(*id) && membership.is_contested(id);
                let is_back = membership.belongs(id) || news.contains(*id);
                let is_wrong = is_back || is_lost || against.contains(*id);
                is_wrong && !stays(id) && !done.contains(*id)
            };
            let wrong: Vec<&DeviceId> = known.clone().filter(must_go).collect();
            if wrong.is_empty() {
                break;
            }
            for id in wrong {
                let last = store.last_that_counted(id, &self.membership, &keep);
                trial.add(&kit, removal(id, last.clone()));
                actions.push(removal(id, last));
                done.insert(id);
            }
            membership = trial.membership();
        }
        if !membership.members.contains_key(&me.id()) {
            let name = clean_computer_name(&answers.computer);
            let action = Action::DeviceAdd { key: me, name };
            trial.add(&kit, action.clone());
            actions.push(action);
            membership = trial.membership();
        }
        let is_right = membership.belongs(&kit)
            && known
                .into_iter()
                .all(|id| membership.belongs(id) == stays(id));
        Plan {
            actions,
            membership,
            is_right,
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
            keep(&mut ring, keys, &me)?;
            let mut store = Store::create(home, key, &genesis)?;
            let report = pull(&mut store, &mut ring, remote)?;
            check_kit(&store, kit)?;
            Ok(Self {
                home: home.to_owned(),
                kit: kit.clone(),
                shown: Shown::new(&store, report),
                opened: Some(Opened { store, ring }),
                tried: None,
            })
        })();
        if result.is_err() {
            clean_up(home, keychain);
        }
        result
    }

    /// What was in the storage. Nothing after a [`Self::finish`] that has failed.
    pub fn store(&self) -> Option<&Store> {
        Some(&self.opened.as_ref()?.store)
    }

    /// The computers for which the person has to say whether they are lost: those that belong to the
    /// brain and the contested ones. A contested one stays out if it is not in [`Answers::back`].
    pub fn computers(&self) -> &BTreeSet<DeviceId> {
        &self.shown.computers
    }

    /// The other computers that are out, and that could be in again with [`Answers::back`]. Perhaps
    /// a thief has shut them out. Most of them are probably just old, so ask apart from the others
    /// whether one of them is missing, and say who has shut it out and when.
    pub fn removed(&self) -> &BTreeSet<DeviceId> {
        &self.shown.removed
    }

    /// Who would belong to the brain after these answers, and which changes would count. Nothing if
    /// there is no [`Self::store`], or if a try with other answers has failed: they are signed here,
    /// and nobody knows whether they have arrived in the storage.
    pub fn preview(&self, answers: &Answers) -> Option<Membership> {
        if self.tried.as_ref().is_some_and(|last| last != answers) {
            return None;
        }
        let plan = self.shown.plan(self.store()?, &self.kit, answers);
        Some(plan.membership)
    }

    /// How many changes to the memory would not count any more after these answers. Nothing if
    /// there is no [`Self::preview`].
    pub fn loss(&self, answers: &Answers) -> Option<usize> {
        let after = self.preview(answers)?;
        let is_lost = |entry: &&Entry| {
            let is_change = !entry.op.action.is_membership();
            is_change && self.shown.membership.counts(&entry.id) && !after.counts(&entry.id)
        };
        Some(self.store()?.entries().filter(is_lost).count())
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

    /// Make this computer a part of the brain. The others are shut out or in again before anybody
    /// gets a new key.
    ///
    /// If this fails, for example because the network does, it can be done again, also with other
    /// answers. After [`SetupError::Changed`], the person has to look at everything once more. After
    /// [`SetupError::Contradiction`], they need other answers. In both cases, nothing was signed.
    pub fn finish(
        &mut self,
        keychain: &dyn Keychain,
        remote: &dyn Remote,
        answers: &Answers,
    ) -> Result<&Store, SetupError> {
        let mut opened = match self.opened.take() {
            Some(opened) if self.tried.as_ref().is_none_or(|last| last == answers) => opened,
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
        let is_same =
            new.shown.computers == self.shown.computers && new.shown.removed == self.shown.removed;
        match new.opened {
            Some(opened) if is_same => Ok(opened),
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
        answers: &Answers,
    ) -> Result<(), SetupError> {
        if self.tried.is_none() && !self.shown.plan(store, &self.kit, answers).is_right {
            return Err(SetupError::Contradiction);
        }
        self.tried = Some(answers.clone());
        // Something can have changed while the person was thinking.
        let report = pull(store, ring, remote)?;
        check_kit(store, &self.kit)?;
        let mut missing = report.missing.difference(&self.shown.missing);
        let is_worse = is_incomplete(&report) && !self.shown.is_incomplete;
        if is_worse || missing.any(|id| !answers.gone.contains(id)) {
            // The person has not heard of that. What is missing now could be gone for good.
            return Err(SetupError::Changed);
        }
        store.write(|w| {
            let plan = self.shown.plan(w.store(), &self.kit, answers);
            // What a lost computer has done since then is void, but somebody else can have added one,
            // too. The person was not asked about it, so it must not get the new key.
            let (known, me) = (&self.shown.membership.members, w.store().me());
            let is_new = |id: &DeviceId| id != me && !known.contains_key(id);
            if !plan.is_right || plan.membership.active().any(|(id, _)| is_new(id)) {
                return Err(SetupError::Changed);
            }
            for action in plan.actions {
                w.add_as(&self.kit, action)?;
            }
            Ok(())
        })?;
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
mod answers;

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
