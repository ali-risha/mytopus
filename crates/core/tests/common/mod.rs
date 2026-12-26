//! Helpers for tests with whole computers that share a storage place.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use mytopus_core::ids::ItemId;
use mytopus_core::items::{Draft, Who};
use mytopus_core::keychain::{Keychain, in_file};
use mytopus_core::keys::{PairCode, SecretKey};
use mytopus_core::op::Kind;
use mytopus_core::pairing::{Invitation, Joining, Step};
use mytopus_core::remote::{Remote, RemoteError, RemoteFile, check_name};
use mytopus_core::setup::{self, Opened, SetupError};
use mytopus_core::spaces::PERSONAL;
use mytopus_core::sync::{Report, SyncError, sync};
use tempfile::TempDir;

/// A storage in memory that can fail.
#[derive(Default)]
pub struct Memory {
    pub files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Fail from this call on. Zero means never.
    pub fail_after: AtomicU64,
    pub calls: AtomicU64,
}

impl Memory {
    fn call(&self) -> Result<(), RemoteError> {
        let calls = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let limit = self.fail_after.load(Ordering::SeqCst);
        if limit != 0 && calls >= limit {
            return Err(RemoteError::Unreachable("no network".into()));
        }
        Ok(())
    }

    pub fn fail_after(&self, calls: u64) {
        self.calls.store(0, Ordering::SeqCst);
        self.fail_after.store(calls, Ordering::SeqCst);
    }

    pub fn names(&self, prefix: &str) -> Vec<String> {
        let files = self.files.lock().unwrap();
        files
            .keys()
            .filter(|n| n.starts_with(prefix))
            .cloned()
            .collect()
    }
}

impl Remote for Memory {
    fn describe(&self) -> String {
        "memory".into()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.call()?;
        let files = self.files.lock().unwrap();
        Ok(files
            .iter()
            .filter(|(name, _)| name.starts_with(prefix))
            .map(|(name, data)| RemoteFile {
                name: name.clone(),
                size: data.len() as u64,
            })
            .collect())
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        self.call()?;
        let files = self.files.lock().unwrap();
        let data = files
            .get(name)
            .ok_or_else(|| RemoteError::NotFound(name.into()))?;
        if data.len() as u64 > max {
            return Err(RemoteError::TooLarge(name.into()));
        }
        Ok(data.clone())
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        check_name(name)?;
        self.call()?;
        let mut files = self.files.lock().unwrap();
        if files.contains_key(name) {
            return Err(RemoteError::AlreadyExists(name.into()));
        }
        files.insert(name.into(), data.to_vec());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        self.call()?;
        self.files.lock().unwrap().remove(name);
        Ok(())
    }
}

pub struct Computer {
    pub opened: Opened,
    pub keychain: Box<dyn Keychain>,
    pub dir: TempDir,
}

impl Computer {
    pub fn first(name: &str) -> (Self, SecretKey) {
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let (opened, kit) = setup::create(dir.path(), &*keychain, name).unwrap();
        let computer = Self {
            opened,
            keychain,
            dir,
        };
        (computer, kit)
    }

    pub fn try_sync(&mut self, remote: &Memory) -> Result<Report, SyncError> {
        sync(&mut self.opened.store, &mut self.opened.ring, remote)
    }

    pub fn sync(&mut self, remote: &Memory) -> Report {
        self.try_sync(remote).unwrap()
    }

    pub fn save(&mut self, text: &str) -> ItemId {
        let draft = Draft::new(Kind::Fact, PERSONAL, text, text);
        self.opened.store.save(&Who::Person, draft).unwrap().id
    }

    pub fn edit(&mut self, id: &ItemId, text: &str) {
        let mut draft = Draft::of(&self.opened.store.view(&Who::Person, id).unwrap());
        draft.text = text.into();
        self.opened.store.save(&Who::Person, draft).unwrap();
    }

    pub fn texts(&self) -> BTreeSet<String> {
        self.opened
            .store
            .views(&Who::Person)
            .iter()
            .map(|v| v.body.text.clone())
            .collect()
    }

    /// Add a further computer with a code, as a person would.
    pub fn invite(&mut self, remote: &Memory, name: &str) -> Self {
        let Opened { store, ring } = &mut self.opened;
        let mut invitation = Invitation::new(remote, store.key().clone()).unwrap();
        let typed = invitation.code().show().to_lowercase();
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let mut joining = Joining::new(PairCode::from_text(&typed).unwrap(), name);
        let step = |joining: &mut Joining| {
            let step = joining.step(dir.path(), &*keychain, remote);
            step.unwrap()
        };
        assert!(invitation.guest(remote).unwrap().is_none());
        assert!(matches!(step(&mut joining), Step::Waiting));
        let guest = invitation.guest(remote).unwrap().unwrap();
        assert_eq!(guest.name(), name);
        let number = guest.number();
        assert!(matches!(step(&mut joining), Step::Compare));
        assert!(joining.say_yes(&number));
        assert!(matches!(step(&mut joining), Step::Waiting));
        invitation.accept(store, ring, remote).unwrap();
        let Step::Done(opened) = step(&mut joining) else {
            panic!("the new computer did not get in");
        };
        joining.clean_up(remote);
        assert!(remote.names("pair/").is_empty());
        Self {
            opened: *opened,
            keychain,
            dir,
        }
    }

    /// The computer that somebody gets who has only the recovery kit.
    pub fn restored(remote: &Memory, kit: &SecretKey, name: &str) -> Result<Self, SetupError> {
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let opened = setup::recover(dir.path(), &*keychain, remote, kit, name)?;
        Ok(Self {
            opened,
            keychain,
            dir,
        })
    }

    /// Copy all files to another computer, which then has the same key.
    pub fn copied(&self) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut open = vec![PathBuf::new()];
        while let Some(path) = open.pop() {
            std::fs::create_dir_all(dir.path().join(&path)).unwrap();
            for entry in std::fs::read_dir(self.dir.path().join(&path)).unwrap() {
                let entry = entry.unwrap();
                let path = path.join(entry.file_name());
                if entry.path().is_dir() {
                    open.push(path);
                } else {
                    std::fs::copy(entry.path(), dir.path().join(path)).unwrap();
                }
            }
        }
        let keychain = in_file(dir.path());
        Self {
            opened: setup::open(dir.path(), &*keychain).unwrap(),
            keychain,
            dir,
        }
    }

    pub fn names(&self) -> Vec<String> {
        let membership = &self.opened.store.state().membership;
        let mut names: Vec<_> = membership.active().map(|(_, m)| m.name.clone()).collect();
        names.sort();
        names
    }
}
