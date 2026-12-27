//! The vault keys on this computer.
//!
//! Each vault key is kept only in wrapped form: one small age file for each device and one for
//! the recovery kit. The same files go to the storage, so that a new computer can open them with
//! the recovery kit alone.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::files;
use crate::ids::{DeviceId, KeyId};
use crate::keys::{KeyError, PublicKey, SecretKey, VaultKey};
use crate::membership::{Epoch, Membership};

/// A wrapped key is about two kilobytes.
pub const MAX_WRAPPED: u64 = 16 << 10;

/// All vault keys this device can open.
pub struct Ring {
    dir: PathBuf,
    me: DeviceId,
    keys: BTreeMap<KeyId, VaultKey>,
}

/// File name of a wrapped key, here and in the storage.
pub fn wrapped_name(key: &KeyId, holder: &DeviceId) -> String {
    format!("{key}-{holder}.age")
}

/// The reverse of [`wrapped_name`].
pub fn parse_wrapped_name(name: &str) -> Option<(KeyId, DeviceId)> {
    let (key, holder) = name.strip_suffix(".age")?.split_once('-')?;
    Some((KeyId::parse(key)?, DeviceId::parse(holder)?))
}

impl Ring {
    pub fn open(dir: &Path, me: &SecretKey) -> io::Result<Self> {
        let mut ring = Self {
            dir: dir.to_owned(),
            me: me.public().id(),
            keys: BTreeMap::new(),
        };
        ring.refresh(me)?;
        Ok(ring)
    }

    /// Read keys that another running program added.
    pub fn refresh(&mut self, me: &SecretKey) -> io::Result<()> {
        for (key, holder) in self.names()? {
            if holder == self.me && !self.keys.contains_key(&key) {
                let path = self.dir.join(wrapped_name(&key, &holder));
                if let Some(data) = files::read(&path, MAX_WRAPPED)?
                    && let Ok(opened) = VaultKey::unwrap(me, &data)
                    && *opened.id() == key
                {
                    self.keys.insert(key, opened);
                }
            }
        }
        Ok(())
    }

    /// All wrapped keys on this computer, also those for other holders.
    pub fn names(&self) -> io::Result<Vec<(KeyId, DeviceId)>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            // Don't make it. Maybe the whole brain is just being put aside.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names = Vec::new();
        for entry in entries {
            names.extend(entry?.file_name().to_str().and_then(parse_wrapped_name));
        }
        Ok(names)
    }

    pub fn wrapped(&self, key: &KeyId, holder: &DeviceId) -> io::Result<Option<Vec<u8>>> {
        files::read(&self.dir.join(wrapped_name(key, holder)), MAX_WRAPPED)
    }

    /// Keep a wrapped key that came from somewhere else.
    pub fn store_wrapped(&self, key: &KeyId, holder: &DeviceId, data: &[u8]) -> io::Result<()> {
        files::replace(&self.dir.join(wrapped_name(key, holder)), data)
    }

    pub fn get(&self, key: &KeyId) -> Option<&VaultKey> {
        self.keys.get(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &VaultKey> {
        self.keys.values()
    }

    /// The keys of the brain that this device has, the newest last.
    ///
    /// It can have others: one whose announcement is still on its way, for example together with
    /// the news that a device was removed. Or a stolen device made one up. Such a key opens files,
    /// but nothing is encrypted with it, and nobody else gets it from here.
    pub fn known<'k, 'm>(
        &'k self,
        membership: &'m Membership,
    ) -> impl Iterator<Item = (&'k VaultKey, &'m Epoch)> {
        membership.epochs.iter().filter_map(|epoch| {
            let key = self.keys.get(&epoch.key)?;
            let proof = epoch.proof.as_ref();
            let is_real = proof.is_none_or(|proof| *proof == key.proof(&epoch.by));
            is_real.then_some((key, epoch))
        })
    }

    /// The key for new files. `None` if somebody who is out can have every key that this device has.
    pub fn current(&self, membership: &Membership) -> Option<&VaultKey> {
        let known = self.known(membership);
        let clean = known.filter(|(_, epoch)| epoch.is_clean);
        clean.last().map(|(key, _)| key)
    }

    /// Wrap a key for its holders, this device included, and keep it.
    pub fn add(
        &mut self,
        key: VaultKey,
        holders: &BTreeMap<DeviceId, &PublicKey>,
    ) -> Result<(), RingError> {
        for (id, holder) in holders {
            self.store_wrapped(key.id(), id, &key.wrap(holder)?)?;
        }
        self.keys.insert(key.id().clone(), key);
        Ok(())
    }

    /// Give a further holder all keys, so that it can also read older files.
    pub fn share_all(&self, holder: &PublicKey) -> Result<(), RingError> {
        for key in self.keys.values() {
            self.store_wrapped(key.id(), &holder.id(), &key.wrap(holder)?)?;
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RingError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Key(#[from] KeyError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_shared_only_with_holders() {
        let (a, b, c) = (
            SecretKey::generate(),
            SecretKey::generate(),
            SecretKey::generate(),
        );
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::open(dir.path(), &a).unwrap();
        let key = VaultKey::generate();
        let id = key.id().clone();
        let (pa, pb) = (a.public(), b.public());
        ring.add(key, &BTreeMap::from([(pa.id(), &pa), (pb.id(), &pb)]))
            .unwrap();
        for holder in [&a, &b] {
            assert!(Ring::open(dir.path(), holder).unwrap().get(&id).is_some());
        }
        assert!(Ring::open(dir.path(), &c).unwrap().get(&id).is_none());
        ring.share_all(&c.public()).unwrap();
        assert!(Ring::open(dir.path(), &c).unwrap().get(&id).is_some());
        assert_eq!(ring.names().unwrap().len(), 3);
    }

    #[test]
    fn names() {
        let (key, holder) = (KeyId::of(b"k"), DeviceId::of(b"d"));
        let name = wrapped_name(&key, &holder);
        assert!(crate::remote::check_name(&format!("keys/{name}")).is_ok());
        assert_eq!(parse_wrapped_name(&name), Some((key, holder)));
        assert_eq!(parse_wrapped_name("x-y.age"), None);
    }
}
