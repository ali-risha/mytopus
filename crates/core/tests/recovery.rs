//! Getting the brain back with the recovery kit when computers are lost or stolen.

mod common;

use std::collections::BTreeSet;

use common::{Computer, Memory};
use mytopus_core::ids::DeviceId;
use mytopus_core::keychain::{Keychain, in_file};
use mytopus_core::keys::SecretKey;
use mytopus_core::setup::{self, Recovery, SetupError, kit_opens};
use mytopus_core::sync::SyncError;
use tempfile::TempDir;

/// A new computer that has nothing but the kit.
struct Newcomer {
    keychain: Box<dyn Keychain>,
    dir: TempDir,
}

impl Newcomer {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            keychain: in_file(dir.path()),
            dir,
        }
    }

    fn open(&self, remote: &Memory, kit: &SecretKey) -> Recovery {
        Recovery::open(self.dir.path(), &*self.keychain, remote, kit).unwrap()
    }

    /// Open the finished brain as the app does.
    fn computer(self, recovery: Recovery) -> Computer {
        drop(recovery);
        Computer {
            opened: setup::open(self.dir.path(), &*self.keychain).unwrap(),
            keychain: self.keychain,
            dir: self.dir,
        }
    }
}

fn ids_of(recovery: &Recovery, names: &[&str]) -> BTreeSet<DeviceId> {
    let members = recovery.store().state().membership.members.iter();
    let found = members.filter(|(_, member)| names.contains(&member.name.as_str()));
    let ids: BTreeSet<DeviceId> = found.map(|(id, _)| id.clone()).collect();
    assert_eq!(ids.len(), names.len());
    ids
}

fn current_key(computer: &Computer) -> mytopus_core::ids::KeyId {
    let membership = &computer.opened.store.state().membership;
    let key = computer.opened.ring.current(membership);
    key.expect("a computer has the newest key").id().clone()
}

#[test]
fn a_stolen_computer_gets_nothing_new_after_a_recovery() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    let mut stolen = desk.invite(&remote, "Stolen");
    let mut tablet = desk.invite(&remote, "Tablet");
    desk.sync(&remote);

    let new = Newcomer::new();
    let before = remote.files.lock().unwrap().clone();
    let mut recovery = new.open(&remote, &kit);
    // Nothing has happened yet that anybody else could see.
    assert_eq!(*remote.files.lock().unwrap(), before);
    let gone = ids_of(&recovery, &["Desk", "Stolen"]);
    recovery.finish(&remote, "New", &gone).unwrap();
    let mut new = new.computer(recovery);
    assert_eq!(new.names(), ["New", "Tablet"]);
    new.save("two");
    new.sync(&remote);
    tablet.sync(&remote);
    let both = BTreeSet::from(["one".into(), "two".into()]);
    assert_eq!((new.texts(), tablet.texts()), (both.clone(), both));

    // The stolen one has neither the new key nor the new text, and its own changes don't count, not
    // even there.
    stolen.save("from the thief");
    assert!(stolen.sync(&remote).removed);
    assert_eq!(stolen.texts(), BTreeSet::from(["one".into()]));
    let key = current_key(&new);
    assert!(stolen.opened.ring.get(&key).is_none());
    assert_eq!(current_key(&tablet), key);
    new.sync(&remote);
    tablet.sync(&remote);
    assert!(!new.texts().contains("from the thief"));
    assert!(!tablet.texts().contains("from the thief"));
}

/// The network can fail at any point. The person then tries it again, and must not end up with
/// two new computers in the list.
#[test]
fn a_recovery_that_failed_can_go_on() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    let start = remote.files.lock().unwrap().clone();
    let mut calls = 0;
    loop {
        calls += 1;
        *remote.files.lock().unwrap() = start.clone();
        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        let gone = ids_of(&recovery, &["Desk"]);
        remote.fail_after(calls);
        let failed = recovery.finish(&remote, "New", &gone).is_err();
        remote.fail_after(0);
        recovery.finish(&remote, "New", &gone).unwrap();
        let mut new = new.computer(recovery);
        assert_eq!(new.names(), ["New"], "failed at call {calls}");
        assert_eq!(new.texts(), BTreeSet::from(["one".into()]));
        new.sync(&remote);
        let key = current_key(&new);
        assert!(kit_opens(&remote, &kit, new.opened.store.vault(), &key).unwrap());
        if !failed {
            break;
        }
    }
    assert!(calls > 5, "it needs more calls than {calls}");
}

/// The keys for a new kit are sent one after the other, and those of an old one are deleted one after
/// the other. Whoever comes in between must not be told that the brain belongs to somebody else.
#[test]
fn a_kit_that_is_being_replaced_gets_the_right_answer() {
    let remote = Memory::default();
    let (mut desk, old) = Computer::first("Desk");
    desk.sync(&remote);
    let laptop = desk.invite(&remote, "Laptop");
    setup::remove_computer(&mut desk.opened.store, laptop.opened.store.me()).unwrap();
    desk.save("one");
    desk.sync(&remote);
    let files = |kit: &SecretKey| {
        let mut files = remote.files.lock().unwrap().clone();
        files.retain(|name, _| name.contains(kit.public().id().as_str()));
        files
    };
    let first = desk.opened.store.genesis().key.clone();
    let mut left = files(&old);
    assert_eq!(left.len(), 2);
    left.retain(|name, _| !name.contains(first.as_str()));
    let kit = SecretKey::generate();
    setup::replace_kit(&mut desk.opened.store, &desk.opened.ring, &kit).unwrap();
    desk.sync(&remote);
    assert!(files(&old).is_empty());

    let open = |kit: &SecretKey| {
        let new = Newcomer::new();
        Recovery::open(new.dir.path(), &*new.keychain, &remote, kit).map(|_| ())
    };
    let later = |change: &(dyn Fn() + Sync), kit: &SecretKey| {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(700));
                change();
            });
            open(kit)
        })
    };
    // One of the old keys is still there, and then it is gone, too.
    remote.files.lock().unwrap().extend(left.clone());
    let clear = || {
        let mut files = remote.files.lock().unwrap();
        files.retain(|name, _| !left.contains_key(name));
    };
    assert!(matches!(later(&clear, &old), Err(SetupError::WrongKit)));

    // The first of the new keys has not arrived yet.
    let mut late = files(&kit);
    late.retain(|name, _| name.contains(first.as_str()));
    assert_eq!(late.len(), 1);
    let mut all = remote.files.lock().unwrap();
    all.retain(|name, _| !late.contains_key(name));
    drop(all);
    let result = open(&kit);
    assert!(matches!(
        result,
        Err(SetupError::Sync(SyncError::Incomplete))
    ));
    let arrive = || remote.files.lock().unwrap().extend(late.clone());
    assert!(later(&arrive, &kit).is_ok());
}

#[test]
fn a_try_that_was_given_up_leaves_nothing() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.sync(&remote);
    let new = Newcomer::new();
    drop(new.open(&remote, &kit));
    let secrets = || std::fs::read_dir(new.dir.path().join("secrets")).unwrap();
    assert_eq!(secrets().count(), 1);
    setup::clean_up(new.dir.path(), &*new.keychain);
    assert_eq!(secrets().count(), 0);
    let _ = new.open(&remote, &kit);
}

#[test]
fn a_kit_is_tested_with_the_copy() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    let vault = desk.opened.store.vault().clone();
    let opens = |kit: &SecretKey, desk: &Computer| {
        kit_opens(&remote, kit, &vault, &current_key(desk)).unwrap()
    };
    assert!(!opens(&kit, &desk), "there is no copy yet");
    desk.sync(&remote);
    assert!(opens(&kit, &desk));
    assert!(!opens(&SecretKey::generate(), &desk));

    let new = SecretKey::generate();
    let before = current_key(&desk);
    setup::replace_kit(&mut desk.opened.store, &desk.opened.ring, &new).unwrap();
    let membership = &desk.opened.store.state().membership;
    assert!(
        desk.opened.ring.current(membership).is_none(),
        "the old kit has the last key"
    );
    let is_known = kit_opens(&remote, &new, &vault, &before).unwrap();
    assert!(!is_known, "the copy does not know it yet");
    desk.sync(&remote);
    assert!(opens(&new, &desk));
    assert!(!opens(&kit, &desk));

    remote.files.lock().unwrap().remove("brain.age");
    let result = kit_opens(&remote, &new, &vault, &current_key(&desk));
    assert!(matches!(result, Err(SyncError::Incomplete)));
}
