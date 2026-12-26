//! Whole computers that share a brain through a storage place that is slow, forgetful or hostile.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use mytopus_core::ids::{ItemId, hex};
use mytopus_core::items::{Draft, Who};
use mytopus_core::keychain::{Keychain, in_file};
use mytopus_core::keys::{PairCode, SecretKey};
use mytopus_core::op::{Action, Kind};
use mytopus_core::pairing::{Invitation, Joining, Step};
use mytopus_core::remote::{Remote, RemoteError, RemoteFile, check_name};
use mytopus_core::setup::{self, Opened, SetupError};
use mytopus_core::spaces::PERSONAL;
use mytopus_core::store::StoreError;
use mytopus_core::sync::{Place, Report, SyncError, look, sync};
use proptest::prelude::*;
use tempfile::TempDir;

/// A storage in memory that can fail.
#[derive(Default)]
struct Memory {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Fail from this call on. Zero means never.
    fail_after: AtomicU64,
    calls: AtomicU64,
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

    fn fail_after(&self, calls: u64) {
        self.calls.store(0, Ordering::SeqCst);
        self.fail_after.store(calls, Ordering::SeqCst);
    }

    fn names(&self, prefix: &str) -> Vec<String> {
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

struct Computer {
    opened: Opened,
    keychain: Box<dyn Keychain>,
    dir: TempDir,
}

impl Computer {
    fn first(name: &str) -> (Self, SecretKey) {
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

    fn try_sync(&mut self, remote: &Memory) -> Result<Report, SyncError> {
        sync(&mut self.opened.store, &mut self.opened.ring, remote)
    }

    fn sync(&mut self, remote: &Memory) -> Report {
        self.try_sync(remote).unwrap()
    }

    fn save(&mut self, text: &str) -> ItemId {
        let draft = Draft::new(Kind::Fact, PERSONAL, text, text);
        self.opened.store.save(&Who::Person, draft).unwrap().id
    }

    fn edit(&mut self, id: &ItemId, text: &str) {
        let mut draft = Draft::of(&self.opened.store.view(&Who::Person, id).unwrap());
        draft.text = text.into();
        self.opened.store.save(&Who::Person, draft).unwrap();
    }

    fn texts(&self) -> BTreeSet<String> {
        self.opened
            .store
            .views(&Who::Person)
            .iter()
            .map(|v| v.body.text.clone())
            .collect()
    }

    /// Add a further computer with a code, as a person would.
    fn invite(&mut self, remote: &Memory, name: &str) -> Self {
        let invitation = Invitation::new(remote).unwrap();
        let typed = invitation.code().show().to_lowercase();
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let mut joining = Joining::new(PairCode::from_text(&typed).unwrap(), name);
        assert!(invitation.request(remote).unwrap().is_none());
        let step = joining.step(dir.path(), &*keychain, remote).unwrap();
        assert!(matches!(step, Step::Waiting));
        let request = invitation.request(remote).unwrap().unwrap();
        assert_eq!(request.name, name);
        invitation
            .accept(
                &mut self.opened.store,
                &mut self.opened.ring,
                remote,
                &request,
            )
            .unwrap();
        let Step::Done(opened) = joining.step(dir.path(), &*keychain, remote).unwrap() else {
            panic!("the new computer did not get in");
        };
        assert!(remote.names("pair/").is_empty());
        Self {
            opened: *opened,
            keychain,
            dir,
        }
    }

    fn names(&self) -> Vec<String> {
        let membership = &self.opened.store.state().membership;
        let mut names: Vec<_> = membership.active().map(|(_, m)| m.name.clone()).collect();
        names.sort();
        names
    }
}

#[test]
fn two_computers_and_recovery() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("Desk");
    a.save("one");
    a.sync(&remote);
    let mut b = a.invite(&remote, "Laptop");
    assert_eq!(b.texts(), a.texts());
    let id = b.save("two");
    b.sync(&remote);
    a.sync(&remote);
    assert_eq!(a.texts(), BTreeSet::from(["one".into(), "two".into()]));
    a.edit(&id, "two and a half");
    a.sync(&remote);
    b.sync(&remote);
    assert_eq!(b.texts(), a.texts());
    assert_eq!(a.names(), ["Desk", "Laptop"]);

    // Nothing to do: nothing is written, and only a few calls are made.
    let files = remote.names("");
    remote.calls.store(0, Ordering::SeqCst);
    assert_eq!(a.sync(&remote), Report::default());
    assert_eq!(remote.names(""), files);
    assert!(remote.calls.load(Ordering::SeqCst) <= 5);

    // Both computers are lost. The printed kit is enough.
    let typed = kit.expose_text().to_lowercase();
    let kit = SecretKey::from_text(&typed).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let opened = setup::recover(dir.path(), &*keychain, &remote, &kit, "New one").unwrap();
    let mut c = Computer {
        opened,
        keychain,
        dir,
    };
    assert_eq!(c.texts(), a.texts());
    assert_eq!(c.names(), ["Desk", "Laptop", "New one"]);
    c.save("three");
    c.sync(&remote);
    a.sync(&remote);
    assert!(a.texts().contains("three"));

    // The brain can be opened again later with what the keychain has.
    let again = setup::open(c.dir.path(), &*c.keychain).unwrap();
    assert_eq!(again.store.views(&Who::Person).len(), 3);
}

#[test]
fn the_storage_sees_nothing_readable() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Alices-Secret-Laptop");
    a.save("Very private text about a surprise party");
    a.sync(&remote);
    a.invite(&remote, "Second-Machine");
    let id = a.opened.store.me().to_string();
    for (name, data) in remote.files.lock().unwrap().iter() {
        let text = String::from_utf8_lossy(data);
        for secret in [
            "Secret-Laptop",
            "surprise",
            "party",
            "Second-Machine",
            "personal",
        ] {
            assert!(!text.contains(secret), "{name}");
        }
        assert!(!text.contains(&id), "{name}");
        assert!(name == "mytopus.json" || text.starts_with("age-encryption.org/v1"));
    }
}

#[test]
fn a_wrong_kit_or_code_gets_nothing() {
    let remote = Memory::default();
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let recover = |remote: &Memory, kit: &SecretKey| {
        setup::recover(dir.path(), &*keychain, remote, kit, "X").map(|_| ())
    };
    let stranger = SecretKey::generate();
    assert!(matches!(
        recover(&remote, &stranger),
        Err(SetupError::NoBrain)
    ));
    let (mut a, kit) = Computer::first("A");
    a.save("x");
    a.sync(&remote);
    assert!(matches!(
        recover(&remote, &stranger),
        Err(SetupError::WrongKit)
    ));
    assert!(!dir.path().join("vault").exists());

    // After a new kit was made, the old one is worth nothing, also for somebody who kept an
    // older copy of the storage.
    let copy = remote.files.lock().unwrap().clone();
    let new = SecretKey::generate();
    setup::replace_kit(&mut a.opened.store, &a.opened.ring, &new).unwrap();
    a.sync(&remote);
    let old = kit.public().id();
    let keys = remote.names("keys/");
    assert!(!keys.iter().any(|name| name.contains(old.as_str())));
    assert!(matches!(recover(&remote, &kit), Err(SetupError::WrongKit)));
    assert!(!dir.path().join("vault").exists());
    let now = remote.files.lock().unwrap().clone();
    remote.files.lock().unwrap().extend(copy);
    assert!(matches!(recover(&remote, &kit), Err(SetupError::WrongKit)));
    assert!(!dir.path().join("vault").exists());
    *remote.files.lock().unwrap() = now;
    a.save("after the change");
    a.sync(&remote);
    recover(&remote, &new).unwrap();

    let mut joining = Joining::new(PairCode::generate(), "X");
    let other = tempfile::tempdir().unwrap();
    let step = joining.step(other.path(), &*keychain, &remote).unwrap();
    assert!(matches!(step, Step::Waiting));
}

#[test]
fn the_person_can_say_no_to_a_new_computer() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let invitation = Invitation::new(&remote).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let mut joining = Joining::new(invitation.code().clone(), "Strange\n\u{7}computer");
    joining.step(dir.path(), &*keychain, &remote).unwrap();
    let request = invitation.request(&remote).unwrap().unwrap();
    assert_eq!(request.name, "Strange computer");
    invitation.refuse(&remote).unwrap();
    let step = joining.step(dir.path(), &*keychain, &remote).unwrap();
    assert!(matches!(step, Step::Refused));
    invitation.clean_up(&remote);
    assert!(remote.names("pair/").is_empty());
    assert_eq!(a.names(), ["A"]);
}

#[test]
fn a_removed_computer_cannot_read_what_comes_later() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let mut c = a.invite(&remote, "C");
    b.sync(&remote);
    let old_keys: Vec<_> = b.opened.ring.keys().map(|k| k.id().clone()).collect();
    let device = b.opened.store.me().clone();
    let last = a.opened.store.heights().get(&device).copied().unwrap_or(0);
    a.opened
        .store
        .write(|w| w.add(Action::DeviceRemove { device, last }).map(|_| ()))
        .map_err(|e: StoreError| e)
        .unwrap();
    // Also what was written before the next sync is none of its business.
    a.save("only for A and C, before the sync");
    a.sync(&remote);
    a.save("only for A and C");
    a.sync(&remote);
    c.sync(&remote);
    assert!(c.texts().contains("only for A and C"));
    let report = b.sync(&remote);
    assert!(report.removed);
    assert!(b.texts().is_empty());
    assert_eq!(c.texts().len(), 2);
    let new = a
        .opened
        .store
        .state()
        .membership
        .current_epoch()
        .key
        .clone();
    assert!(!old_keys.contains(&new));
    assert!(b.opened.ring.get(&new).is_none());
    // What it writes is ignored, and it is told so.
    let draft = Draft::new(Kind::Fact, PERSONAL, "", "from the thief");
    assert!(b.opened.store.save(&Who::Person, draft).is_err());
}

#[test]
fn erasing_reaches_the_storage() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let id = a.save("to be erased");
    a.save("to be kept");
    a.sync(&remote);
    b.sync(&remote);
    let mut skill = Draft::new(Kind::Skill, PERSONAL, "s", "text");
    skill
        .files
        .insert("a.txt".into(), Some(b"file to be erased".to_vec()));
    let skill = b.opened.store.save(&Who::Person, skill).unwrap().id;
    b.sync(&remote);
    a.sync(&remote);
    let before = remote.names("packs/");
    for id in [&id, &skill] {
        a.opened.store.forget(&Who::Person, id).unwrap();
    }
    a.sync(&remote);
    // Every pack that had it is gone. Look into the new ones with the keys.
    let after = remote.names("packs/");
    assert!(before.iter().filter(|n| after.contains(n)).count() < before.len());
    for name in &after {
        let data = remote.get(name, u64::MAX).unwrap();
        let pack =
            mytopus_core::pack::Pack::open(a.opened.store.vault(), a.opened.ring.keys(), &data)
                .unwrap();
        for blob in pack.blobs.values() {
            let text = String::from_utf8_lossy(&blob.data);
            assert!(!text.contains("to be erased"), "{name}: {text}");
        }
    }
    b.sync(&remote);
    assert_eq!(b.texts(), BTreeSet::from(["to be kept".into()]));
    let files = walk(b.dir.path());
    assert!(!files.is_empty());
    for file in files {
        let text = std::fs::read(&file).unwrap();
        assert!(
            !String::from_utf8_lossy(&text).contains("to be erased"),
            "{file:?}"
        );
    }
    // A new computer still gets everything else.
    let c = b.invite(&remote, "C");
    assert_eq!(c.texts(), b.texts());
}

#[test]
fn many_small_packs_are_merged() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    for i in 0..45 {
        a.save(&format!("fact {i}"));
        a.sync(&remote);
    }
    assert!(remote.names("packs/").len() < 20);
    b.sync(&remote);
    assert_eq!(b.texts().len(), 45);
    let c = b.invite(&remote, "C");
    assert_eq!(c.texts().len(), 45);
}

#[test]
fn moving_to_another_storage() {
    let (old, new) = (Memory::default(), Memory::default());
    let (mut a, kit) = Computer::first("A");
    a.save("one");
    a.sync(&old);
    let mut b = a.invite(&old, "B");
    b.save("two");
    b.sync(&old);
    assert_eq!(look(&new, None).unwrap(), Place::Empty);
    // B moves first, without A knowing about it yet.
    b.sync(&new);
    let known = Some((&a.opened.store, &a.opened.ring));
    assert_eq!(look(&new, known).unwrap(), Place::Ours);
    a.sync(&new);
    assert_eq!(a.texts().len(), 2);
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let c = setup::recover(dir.path(), &*keychain, &new, &kit, "C").unwrap();
    assert_eq!(c.store.views(&Who::Person).len(), 2);

    // A place with the brain of somebody else is never touched.
    let (mut stranger, _) = Computer::first("S");
    let before = new.names("");
    assert!(matches!(
        stranger.try_sync(&new),
        Err(SyncError::OtherBrain)
    ));
    assert_eq!(new.names(""), before);
    let known = Some((&stranger.opened.store, &stranger.opened.ring));
    assert_eq!(look(&new, known).unwrap(), Place::Other);
}

#[test]
fn damaged_and_foreign_files_do_no_harm() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let put = |name: &str, data: &[u8]| {
        remote
            .files
            .lock()
            .unwrap()
            .insert(name.into(), data.to_vec());
    };
    put(&format!("packs/{}.age", hex(&[1; 16])), b"garbage");
    put(&format!("packs/{}.age", hex(&[2; 16])), b"");
    put("packs/readme.txt", &[0; 3000]);
    put("keys/x.age", b"garbage");
    let mine = format!("keys/{}-{}.age", hex(&[3; 16]), b.opened.store.me());
    put(&mine, b"not a key");
    // One real pack loses its end.
    a.save("two");
    a.sync(&remote);
    let known = b.opened.store.heights();
    let broken = remote.names("packs/").into_iter().find(|name| {
        let data = remote.get(name, u64::MAX).unwrap();
        mytopus_core::pack::Pack::open(a.opened.store.vault(), a.opened.ring.keys(), &data)
            .is_ok_and(|p| {
                p.ops.iter().any(|s| {
                    let op = s.read().unwrap();
                    op.seq > known.get(&op.dev).copied().unwrap_or(0)
                })
            })
    });
    let broken = broken.unwrap();
    let whole = remote.get(&broken, u64::MAX).unwrap();
    put(&broken, &whole[..whole.len() / 2]);
    let report = b.sync(&remote);
    assert_eq!(report.unreadable, 4);
    assert_eq!(b.texts().len(), 1);
    // The rest arrives a little later, as with some cloud drives.
    put(&broken, &whole);
    b.sync(&remote);
    assert_eq!(b.texts().len(), 2);
}

#[test]
fn a_provider_that_holds_back_files_is_noticed() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Desk");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let mut c = a.invite(&remote, "C");
    b.sync(&remote);
    c.sync(&remote);
    let before = remote.names("packs/");
    let id = a.save("from a");
    a.sync(&remote);
    let hidden: Vec<_> = remote
        .names("packs/")
        .into_iter()
        .filter(|n| !before.contains(n))
        .map(|n| (n.clone(), remote.get(&n, u64::MAX).unwrap()))
        .collect();
    b.sync(&remote);
    b.edit(&id, "changed by b");
    b.sync(&remote);
    for (name, _) in &hidden {
        remote.delete(name).unwrap();
    }
    for _ in 0..2 {
        let report = c.sync(&remote);
        assert_eq!(
            report.missing,
            BTreeSet::from([a.opened.store.me().clone()])
        );
        assert!(c.texts().is_empty());
    }
    for (name, data) in hidden {
        remote.put_new(&name, &data).unwrap();
    }
    assert!(c.sync(&remote).missing.is_empty());
    assert_eq!(c.texts(), BTreeSet::from(["changed by b".into()]));
}

#[test]
fn a_copied_computer_is_told_to_set_itself_up_again() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let copy = tempfile::tempdir().unwrap();
    for file in walk(a.dir.path()) {
        let target = copy.path().join(file.strip_prefix(a.dir.path()).unwrap());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(&file, &target).unwrap();
    }
    let keychain = in_file(copy.path());
    let mut twin = Computer {
        opened: setup::open(copy.path(), &*keychain).unwrap(),
        keychain,
        dir: copy,
    };
    a.save("from the real one");
    a.sync(&remote);
    twin.save("from the copy");
    let report = twin.sync(&remote);
    assert_eq!(report.forked, BTreeSet::from([a.opened.store.me().clone()]));
    // The copy did not disturb the others.
    let report = a.sync(&remote);
    assert!(report.forked.is_empty(), "{report:?}");
    let b = a.invite(&remote, "B");
    assert_eq!(b.texts(), a.texts());
}

#[test]
fn a_restored_backup_gets_its_own_later_changes_back() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let backup = tempfile::tempdir().unwrap();
    for file in walk(a.dir.path()) {
        let target = backup.path().join(file.strip_prefix(a.dir.path()).unwrap());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(&file, &target).unwrap();
    }
    a.save("two");
    a.sync(&remote);
    let keychain = in_file(backup.path());
    let mut restored = Computer {
        opened: setup::open(backup.path(), &*keychain).unwrap(),
        keychain,
        dir: backup,
    };
    let report = restored.sync(&remote);
    assert!(report.forked.is_empty());
    assert_eq!(restored.texts(), a.texts());
    restored.save("three");
    restored.sync(&remote);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 12, max_shrink_iters: 50, ..ProptestConfig::default() })]

    /// The network fails at any point, again and again. In the end nothing is lost.
    #[test]
    fn a_network_that_fails_at_any_time(steps in proptest::collection::vec((0..3_usize, 0..4_u8, 1..14_u64), 1..14)) {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.sync(&remote);
        let b = a.invite(&remote, "B");
        let c = a.invite(&remote, "C");
        let mut all = [a, b, c];
        let mut expected = BTreeSet::new();
        for (n, (who, what, fail)) in steps.into_iter().enumerate() {
            let computer = &mut all[who];
            match what {
                0 | 1 => {
                    let text = format!("fact {n}");
                    computer.save(&text);
                    expected.insert(text);
                }
                2 => {
                    let views = computer.opened.store.views(&Who::Person);
                    if let Some(view) = views.first() {
                        let text = view.body.text.clone();
                        computer.opened.store.forget(&Who::Person, &view.id).unwrap();
                        expected.remove(&text);
                    }
                }
                _ => {}
            }
            remote.fail_after(fail);
            let _ = computer.try_sync(&remote);
            remote.fail_after(0);
        }
        for _ in 0..2 {
            for computer in &mut all {
                let report = computer.sync(&remote);
                prop_assert!(report.forked.is_empty() && report.refused == 0);
            }
        }
        for computer in &mut all {
            computer.sync(&remote);
            prop_assert_eq!(&computer.texts(), &expected);
        }
        let new = all[0].invite(&remote, "D");
        prop_assert_eq!(&new.texts(), &expected);
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}
