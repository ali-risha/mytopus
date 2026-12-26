//! Making a brain on this computer, opening it, and getting it back with the recovery kit.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::files;
use crate::ids::{DeviceId, KeyId, VaultId, hex, random_bytes};
use crate::keychain::{Keychain, KeychainError};
use crate::keys::{SecretKey, VaultKey};
use crate::op::{Action, FORMAT, SignedGenesis, check_recovery_proof, recovery_proof};
use crate::remote::Remote;
use crate::ring::{Ring, RingError, parse_wrapped_name};
use crate::store::{Store, StoreError, now_ms};
use crate::sync::{Place, SyncError, look, pull, read_brain, sync, wrapped_for};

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

/// Names of computers are shown on other computers, so keep them short and in one line.
pub fn clean_computer_name(name: &str) -> String {
    let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if short.is_empty() {
        "Computer".into()
    } else {
        short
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

/// The vault keys that this recovery kit opens in the storage.
fn keys_for(remote: &dyn Remote, kit: &SecretKey) -> Result<Vec<VaultKey>, SyncError> {
    let wrapped = wrapped_for(remote, &kit.public().id())?;
    let keys = wrapped.iter().filter_map(|(name, data)| {
        let (id, _) = parse_wrapped_name(name)?;
        let key = VaultKey::unwrap(kit, data).ok()?;
        (*key.id() == id).then_some(key)
    });
    Ok(keys.collect())
}

/// The vault keys that this recovery kit opens in the storage, and the first record. `None` if it
/// opens nothing.
///
/// A kit that opens some key belongs to this brain. If the first record does not open with it, then
/// something is missing at the moment, for example because another computer is sending the keys of a
/// new kit one after the other, or is deleting those of an old one.
fn open_with_kit(
    remote: &dyn Remote,
    kit: &SecretKey,
) -> Result<Option<(Vec<VaultKey>, SignedGenesis)>, SyncError> {
    for number in 0..LOOKS {
        if number > 0 {
            thread::sleep(NEXT_LOOK);
        }
        let keys = keys_for(remote, kit)?;
        if keys.is_empty() {
            return Ok(None);
        }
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
    let result = recovery.finish(remote, computer, &BTreeSet::new());
    if result.is_err() {
        clean_up(home, keychain);
    }
    result.map(|()| recovery.opened)
}

/// A brain that was opened with the recovery kit. This computer does not belong to it yet, and
/// nothing has changed in the storage. So the person can say first which computers are lost.
pub struct Recovery {
    opened: Opened,
    kit: SecretKey,
    missing: BTreeSet<DeviceId>,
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
            if !kit_fits(&store, kit) {
                return Err(SetupError::WrongKit);
            }
            Ok(Self {
                opened: Opened { store, ring },
                kit: kit.clone(),
                missing: report.missing,
            })
        })();
        if result.is_err() {
            clean_up(home, keychain);
        }
        result
    }

    /// What was in the storage.
    pub fn store(&self) -> &Store {
        &self.opened.store
    }

    /// Computers whose changes had not arrived completely. What is missing of a computer that is
    /// shut out does not count later either.
    pub fn missing(&self) -> &BTreeSet<DeviceId> {
        &self.missing
    }

    /// Make this computer a part of the brain. Those that are gone are shut out before anybody
    /// gets a new key. If this fails, for example because the network does, it can be done again
    /// with the same answers.
    pub fn finish(
        &mut self,
        remote: &dyn Remote,
        computer: &str,
        gone: &BTreeSet<DeviceId>,
    ) -> Result<(), SetupError> {
        let Opened { store, ring } = &mut self.opened;
        // Something can have changed while the person was thinking.
        pull(store, ring, remote)?;
        if !kit_fits(store, &self.kit) {
            return Err(SetupError::WrongKit);
        }
        let me = store.key().public();
        store.write(|w| {
            let membership = w.store().state().membership.clone();
            for (id, _) in membership.active().filter(|(id, _)| gone.contains(id)) {
                let action = removal(w.store(), id);
                w.add_as(&self.kit, action)?;
            }
            if !membership.members.contains_key(&me.id()) {
                let name = clean_computer_name(computer);
                w.add_as(&self.kit, Action::DeviceAdd { key: me, name })?;
            }
            Ok::<_, StoreError>(())
        })?;
        let report = sync(store, ring, remote)?;
        if report.busy {
            return Err(StoreError::Busy.into());
        }
        Ok(())
    }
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

/// Whether this is the kit that is valid now, and whether its owner made it for this brain.
pub fn kit_fits(store: &Store, kit: &SecretKey) -> bool {
    let id = kit.public().id();
    let proven = store.genesis().recovery.id() == id
        || store.entries().any(|entry| {
            matches!(&entry.op.action, Action::RecoverySet { key, proof }
                if key.id() == id && check_recovery_proof(store.vault(), key, proof))
        });
    proven && store.state().membership.recovery_id == id
}

/// Make this the recovery kit from now on. The old one stops working. The next sync gives the
/// new kit all keys and makes a new vault key that the old kit doesn't know.
pub fn replace_kit(store: &mut Store, ring: &Ring, kit: &SecretKey) -> Result<(), SetupError> {
    ring.share_all(&kit.public())?;
    let action = Action::RecoverySet {
        key: kit.public(),
        proof: recovery_proof(store.vault(), kit),
    };
    store.write(|w| w.add(action).map(|_| ()))?;
    Ok(())
}

/// Remove a computer from the brain. What it changed so far stays. The next sync tells it, and
/// gives everybody else a new vault key. Bring this computer up to date first, because changes of
/// the removed one that have not arrived here will be ignored.
pub fn remove_computer(store: &mut Store, id: &DeviceId) -> Result<(), StoreError> {
    let action = removal(store, id);
    store.write(|w| w.add(action).map(|_| ()))
}

/// The change that removes a computer. Everything counts that has arrived from it here.
fn removal(store: &Store, id: &DeviceId) -> Action {
    Action::DeviceRemove {
        device: id.clone(),
        last: store.heights().get(id).copied().unwrap_or(0),
    }
}

/// Finish joining a brain after another computer said yes. `None` if not everything that is
/// needed has arrived in the storage yet.
pub(crate) fn join(
    home: &Path,
    keychain: &dyn Keychain,
    remote: &dyn Remote,
    key: &SecretKey,
    genesis: &SignedGenesis,
    limits: BTreeMap<DeviceId, u64>,
) -> Result<Option<Opened>, SetupError> {
    if Store::exists(home) {
        return Err(StoreError::Exists.into());
    }
    let result = (|| {
        keep_key(home, keychain, key)?;
        let mut ring = Ring::open(&keys_dir(home), key)?;
        let mut store = Store::create(home, key.clone(), genesis)?;
        store.set_limits(limits)?;
        match sync(&mut store, &mut ring, remote) {
            Ok(_) => {}
            // The keys for this computer are still on their way.
            Err(SyncError::OtherBrain | SyncError::Incomplete) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        let me = key.public().id();
        let is_member = store.state().membership.active().any(|(id, _)| *id == me);
        Ok(is_member.then_some(Opened { store, ring }))
    })();
    if !matches!(result, Ok(Some(_))) {
        clean_up(home, keychain);
    }
    result
}
