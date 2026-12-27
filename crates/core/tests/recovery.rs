//! Getting the brain back with the recovery kit when computers are lost or stolen.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{Computer, Memory};
use mytopus_core::ids::DeviceId;
use mytopus_core::keychain::{Keychain, in_file};
use mytopus_core::keys::SecretKey;
use mytopus_core::op::{Action, Heads, recovery_proof};
use mytopus_core::setup::{self, Answers, Recovery, SetupError, kit_opens};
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

    fn try_open(&self, remote: &Memory, kit: &SecretKey) -> Result<Recovery, SetupError> {
        Recovery::open(self.dir.path(), &*self.keychain, remote, kit)
    }

    fn open(&self, remote: &Memory, kit: &SecretKey) -> Recovery {
        self.try_open(remote, kit).unwrap()
    }

    fn try_finish(
        &self,
        remote: &Memory,
        recovery: &mut Recovery,
        gone: &BTreeSet<DeviceId>,
    ) -> Result<(), SetupError> {
        self.try_answers(remote, recovery, &answers(gone, &BTreeSet::new()))
    }

    fn try_answers(
        &self,
        remote: &Memory,
        recovery: &mut Recovery,
        answers: &Answers,
    ) -> Result<(), SetupError> {
        let result = recovery.finish(&*self.keychain, remote, answers);
        result.map(|_| ())
    }

    fn finish(&self, remote: &Memory, recovery: &mut Recovery, gone: &BTreeSet<DeviceId>) {
        self.try_finish(remote, recovery, gone).unwrap();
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

fn answers(gone: &BTreeSet<DeviceId>, back: &BTreeSet<DeviceId>) -> Answers {
    Answers {
        computer: "New".into(),
        gone: gone.clone(),
        back: back.clone(),
    }
}

/// The names of the computers that would be in after these answers.
fn expected(recovery: &Recovery, answers: &Answers) -> Vec<String> {
    let membership = recovery.preview(answers).unwrap();
    let mut names: Vec<_> = membership.active().map(|(_, m)| m.name.clone()).collect();
    names.sort();
    names
}

fn remove(by: &mut Computer, other: &Computer) {
    setup::remove_computer(&mut by.opened.store, other.opened.store.me()).unwrap();
}

/// A desk with the kit, and more computers that all know each other.
fn some_computers<const N: usize>(remote: &Memory, names: [&str; N]) -> ([Computer; N], SecretKey) {
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(remote);
    let mut others = names.map(|name| desk.invite(remote, name));
    desk.sync(remote);
    for computer in &mut others {
        computer.sync(remote);
    }
    (others, kit)
}

fn ids_of(recovery: &Recovery, names: &[&str]) -> BTreeSet<DeviceId> {
    let members = &recovery.store().unwrap().state().membership.members;
    let members = members.iter();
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
    new.finish(&remote, &mut recovery, &gone);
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
        let failed = new.try_finish(&remote, &mut recovery, &gone).is_err();
        remote.fail_after(0);
        new.finish(&remote, &mut recovery, &gone);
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

/// The person changes their mind after a try that has failed. Either only the new answers count,
/// or the first ones have arrived already. Then the person has to hear of it.
#[test]
fn other_answers_after_a_failed_try_are_not_ignored() {
    let start = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&start);
    let tablet = desk.invite(&start, "Tablet");
    desk.sync(&start);
    drop(tablet);
    let start = start.files.into_inner().unwrap();
    let (mut has_new, mut has_first) = (false, false);
    for calls in 1.. {
        let remote = Memory::default();
        *remote.files.lock().unwrap() = start.clone();
        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        let both = ids_of(&recovery, &["Desk", "Tablet"]);
        let one = ids_of(&recovery, &["Desk"]);
        remote.fail_after(calls);
        let is_done = new.try_finish(&remote, &mut recovery, &both).is_ok();
        // Nobody can say now what the new answers would lead to.
        let preview = |gone| recovery.preview(&answers(gone, &BTreeSet::new()));
        assert!(preview(&both).is_some());
        assert!(preview(&one).is_none());
        // It can fail once more before it goes on.
        remote.fail_after(3);
        assert!(new.try_finish(&remote, &mut recovery, &one).is_err());
        remote.fail_after(0);
        let result = new.try_finish(&remote, &mut recovery, &one);
        // What everybody else sees now.
        let look = Newcomer::new();
        let look = look.open(&remote, &kit);
        let membership = &look.store().unwrap().state().membership;
        let mut seen: Vec<_> = membership.active().map(|(_, m)| &m.name).collect();
        seen.sort();
        match result {
            Ok(()) => {
                has_new = true;
                assert_eq!(seen, ["New", "Tablet"], "failed at call {calls}");
            }
            Err(SetupError::Changed) => {
                has_first = true;
                assert!(recovery.store().is_none());
                assert!(!new.dir.path().join("vault").exists());
                // That others are shut out arrives before the new computer does.
                let is_first = seen.is_empty() || seen == ["New"];
                assert!(is_first, "failed at call {calls}: {seen:?}");
            }
            Err(e) => panic!("failed at call {calls}: {e:?}"),
        }
        if is_done {
            break;
        }
    }
    assert!(has_new && has_first);
}

/// A stolen computer goes on while the person is looking at the question.
#[test]
fn what_happens_while_the_person_thinks_does_not_slip_through() {
    for is_lost in [true, false] {
        let remote = Memory::default();
        let (mut desk, kit) = Computer::first("Desk");
        desk.save("one");
        desk.sync(&remote);
        let mut laptop = desk.invite(&remote, "Laptop");
        desk.sync(&remote);
        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        let gone = match is_lost {
            true => ids_of(&recovery, &["Laptop"]),
            false => BTreeSet::new(),
        };

        laptop.save("from the laptop");
        laptop.invite(&remote, "Friend");
        let before = remote.files.lock().unwrap().clone();
        let result = new.try_finish(&remote, &mut recovery, &gone);
        if is_lost {
            result.unwrap();
            let new = new.computer(recovery);
            assert_eq!(new.names(), ["Desk", "New"]);
            assert_eq!(new.texts(), BTreeSet::from(["one".into()]));
        } else {
            // They were not asked about this one.
            assert!(matches!(result, Err(SetupError::Changed)), "{result:?}");
            assert_eq!(*remote.files.lock().unwrap(), before);
        }
    }
}

/// A stolen computer was removed long ago, but it can still write to the storage. While the person
/// is thinking, it brings in somebody else, who then removes a computer that the person has. Nobody
/// has asked about this new one, but the person must not have to begin again because of a thief.
#[test]
fn whoever_a_removed_computer_brings_in_does_not_stop_a_recovery() {
    for is_kit in [false, true] {
        let remote = Memory::default();
        let ([mut laptop, mut stolen], kit) = some_computers(&remote, ["Laptop", "Stolen"]);
        // The thief prepares this without hearing of the removal.
        let elsewhere = Memory::default();
        *elsewhere.files.lock().unwrap() = remote.files.lock().unwrap().clone();
        remove(&mut laptop, &stolen);
        laptop.save("two");
        laptop.sync(&remote);
        if is_kit {
            let other = SecretKey::generate();
            let store = &mut stolen.opened.store;
            let new = Action::RecoverySet {
                key: other.public(),
                proof: recovery_proof(store.vault(), &other),
                old: BTreeMap::new(),
            };
            let cut = Action::DeviceRemove {
                device: laptop.opened.store.me().clone(),
                last: Heads::new(),
            };
            store.write(|w| w.add(new)).unwrap();
            store.write(|w| w.add_as(&other, cut)).unwrap();
        } else {
            let mut friend = stolen.invite(&elsewhere, "Friend");
            remove(&mut friend, &laptop);
            friend.sync(&elsewhere);
        }
        stolen.sync(&elsewhere);

        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        let gone = ids_of(&recovery, &["Desk"]);
        // The thief leaves out what needs a new key. A file that can't be read stops every recovery,
        // because nobody can say whose it is.
        let ring = &stolen.opened.ring;
        let key = ring.get(&stolen.opened.store.genesis().key).unwrap();
        for (name, file) in elsewhere.files.lock().unwrap().iter() {
            if name.starts_with("packs/") && key.open(file, 1 << 20).is_ok() {
                let mut files = remote.files.lock().unwrap();
                files.entry(name.clone()).or_insert_with(|| file.clone());
            }
        }
        new.finish(&remote, &mut recovery, &gone);
        let new = new.computer(recovery);
        assert_eq!(new.names(), ["Laptop", "New"]);
        let both = BTreeSet::from(["one".into(), "two".into()]);
        assert_eq!(new.texts(), both);
        assert!(!laptop.sync(&remote).removed);
        assert_eq!(laptop.texts(), both);
    }
}

/// Get the brain back while the program of a cloud drive is still copying it to this new computer.
/// `late` has something else in it until then, or is not there at all. Returns whether the person
/// was told that something is missing, and what is in the brain in the end.
fn recover_too_early(
    remote: &Memory,
    kit: &SecretKey,
    late: &str,
    until_then: Option<Vec<u8>>,
) -> (bool, BTreeSet<String>) {
    let whole = remote.files.lock().unwrap().remove(late).unwrap();
    if let Some(part) = until_then {
        remote.files.lock().unwrap().insert(late.into(), part);
    }
    let new = Newcomer::new();
    let mut recovery = new.open(remote, kit);
    let is_told = !recovery.missing().is_empty() || recovery.is_incomplete();
    let gone = ids_of(&recovery, &["Desk"]);
    new.finish(remote, &mut recovery, &gone);
    let mut new = new.computer(recovery);
    remote.files.lock().unwrap().insert(late.into(), whole);
    new.sync(remote);
    (is_told, new.texts())
}

/// What is missing of a lost computer stays out for good, so the person has to hear of it before
/// they go on.
#[test]
fn a_file_that_is_not_complete_yet_is_not_passed_over_in_silence() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    let before = remote.names("packs/");
    desk.save("two");
    desk.sync(&remote);
    let mut packs = remote.names("packs/").into_iter();
    let newest = packs.find(|name| !before.contains(name)).unwrap();
    let half = {
        let files = remote.files.lock().unwrap();
        files[&newest][..files[&newest].len() / 2].to_vec()
    };
    let (is_told, texts) = recover_too_early(&remote, &kit, &newest, Some(half));
    assert!(
        is_told,
        "nobody said it, and now only this is left: {texts:?}"
    );
}

/// The same with the newest key. All files that were made since a computer was removed need it.
#[test]
fn a_key_that_has_not_arrived_is_not_passed_over_in_silence() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    let laptop = desk.invite(&remote, "Laptop");
    setup::remove_computer(&mut desk.opened.store, laptop.opened.store.me()).unwrap();
    desk.sync(&remote);
    desk.save("two");
    desk.sync(&remote);
    let late = format!("keys/{}-{}.age", current_key(&desk), kit.public().id());
    let (is_told, texts) = recover_too_early(&remote, &kit, &late, None);
    assert!(
        is_told,
        "nobody said it, and now only this is left: {texts:?}"
    );
}

/// Everything was there when the person looked, but not any more when they go on.
#[test]
fn a_copy_that_gets_worse_in_the_meantime_stops_the_recovery() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    let new = Newcomer::new();
    let mut recovery = new.open(&remote, &kit);
    assert!(!recovery.is_incomplete());
    let gone = ids_of(&recovery, &["Desk"]);
    let before = remote.names("packs/");
    desk.save("two");
    desk.sync(&remote);
    let mut packs = remote.names("packs/").into_iter();
    let newest = packs.find(|name| !before.contains(name)).unwrap();
    remote
        .files
        .lock()
        .unwrap()
        .get_mut(&newest)
        .unwrap()
        .truncate(40);
    let result = new.try_finish(&remote, &mut recovery, &gone);
    assert!(matches!(result, Err(SetupError::Changed)), "{result:?}");
}

fn is_too_early(result: Result<Recovery, SetupError>) -> bool {
    matches!(result, Err(SetupError::Sync(SyncError::Incomplete)))
}

/// Nobody may read that their kit is the wrong one while the files with the keys are on their way.
/// It is all that they have left.
#[test]
fn a_kit_is_not_called_wrong_too_early() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    let whole = remote.files.lock().unwrap().clone();
    let open = |kit: &SecretKey| Newcomer::new().try_open(&remote, kit);
    let is_wrong = |kit: &SecretKey| matches!(open(kit), Err(SetupError::WrongKit));

    // Not a single key is there, or only the first half of the one for this kit.
    let mut files = remote.files.lock().unwrap();
    files.retain(|name, _| !name.starts_with("keys/"));
    drop(files);
    assert!(is_too_early(open(&kit)));
    let id = kit.public().id();
    let mine = whole.iter().find(|(name, _)| name.contains(id.as_str()));
    let (name, data) = mine.unwrap();
    let half = data[..data.len() / 2].to_vec();
    remote.files.lock().unwrap().insert(name.clone(), half);
    assert!(is_too_early(open(&kit)));
    assert!(is_wrong(&SecretKey::generate()));

    // Everything of a new kit has arrived but the file which says that it has replaced the old one.
    *remote.files.lock().unwrap() = whole;
    let before = remote.names("packs/");
    let new = SecretKey::generate();
    setup::replace_kit(&mut desk.opened.store, &desk.opened.ring, &new).unwrap();
    desk.sync(&remote);
    let whole = remote.files.lock().unwrap().clone();
    let mut files = remote.files.lock().unwrap();
    files.retain(|name, _| !name.starts_with("packs/") || before.contains(name));
    drop(files);
    assert!(is_too_early(open(&new)));
    *remote.files.lock().unwrap() = whole;
    assert!(open(&new).is_ok());
    assert!(is_wrong(&kit));
}

/// The program ends in the middle of it, at every possible moment. Nothing is left on the new
/// computer, so the person begins anew with nothing but the kit.
#[test]
fn a_recovery_can_begin_anew_after_the_program_was_ended() {
    let start = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&start);
    let laptop = desk.invite(&start, "Laptop");
    setup::remove_computer(&mut desk.opened.store, laptop.opened.store.me()).unwrap();
    desk.save("two");
    desk.sync(&start);
    let start = start.files.into_inner().unwrap();
    let all = |recovery: &Recovery| {
        let members = &recovery.store().unwrap().state().membership;
        members.active().map(|(id, _)| id.clone()).collect()
    };
    for calls in 1.. {
        let remote = Memory::default();
        *remote.files.lock().unwrap() = start.clone();
        remote.fail_after(calls);
        let first = Newcomer::new();
        let is_done = first.try_open(&remote, &kit).is_ok_and(|mut recovery| {
            let gone = all(&recovery);
            first.try_finish(&remote, &mut recovery, &gone).is_ok()
        });
        remote.fail_after(0);
        drop(first);

        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        assert!(recovery.missing().is_empty(), "ended at call {calls}");
        let gone = all(&recovery);
        new.finish(&remote, &mut recovery, &gone);
        let mut new = new.computer(recovery);
        new.sync(&remote);
        let both = BTreeSet::from(["one".into(), "two".into()]);
        assert_eq!(new.texts(), both, "ended at call {calls}");
        assert_eq!(new.names(), ["New"], "ended at call {calls}");
        if is_done {
            assert!(calls > 10, "it needs more calls than {calls}");
            break;
        }
    }
}

/// Somebody has found the old kit and runs the storage. They still have a copy from the time before
/// the kit was replaced, get in there, remove the computer, and mix the two copies. Nobody can tell
/// from that who is right, and there is no other computer that could decide it. So everybody is
/// locked out. But the thief gets in nowhere either, and reads nothing new.
#[test]
fn a_replaced_kit_gets_in_nowhere_but_the_old_copy() {
    let remote = Memory::default();
    let (mut desk, old) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    let copy = Memory::default();
    *copy.files.lock().unwrap() = remote.files.lock().unwrap().clone();
    let kit = SecretKey::generate();
    setup::replace_kit(&mut desk.opened.store, &desk.opened.ring, &kit).unwrap();
    desk.save("two");
    desk.sync(&remote);

    let thief = Newcomer::new();
    let mut recovery = thief.open(&copy, &old);
    let gone = ids_of(&recovery, &["Desk"]);
    thief.finish(&copy, &mut recovery, &gone);
    let mut thief = thief.computer(recovery);
    thief.save("from the thief");
    thief.sync(&copy);
    assert_eq!(thief.names(), ["New"]);
    let mixed = copy.files.into_inner().unwrap();
    for (name, data) in mixed {
        remote.files.lock().unwrap().entry(name).or_insert(data);
    }

    for _ in 0..2 {
        assert!(desk.sync(&remote).removed);
        assert!(thief.sync(&remote).removed);
    }
    let me = desk.opened.store.me().clone();
    for computer in [&desk, &thief] {
        assert_eq!(computer.names(), [""; 0]);
        let membership = &computer.opened.store.state().membership;
        assert!(membership.is_contested(&me));
    }
    thief.opened.store.read_as(&me, BTreeMap::new());
    assert_eq!(thief.texts(), BTreeSet::from(["one".into()]));
    for kit in [&old, &kit] {
        let result = Newcomer::new().try_open(&remote, kit).map(|_| ());
        assert!(matches!(result, Err(SetupError::WrongKit)), "{result:?}");
    }
    // Everything is still there on the computer. The person can start a new brain with it.
    desk.opened.store.read_as(&me, BTreeMap::new());
    assert_eq!(desk.names(), ["Desk"]);
    let both = BTreeSet::from(["one".into(), "two".into()]);
    assert_eq!(desk.texts(), both);
}

/// A stolen computer has removed one that the person still has, perhaps with the help of a friend.
/// That one had removed the stolen computer as well, or has not even noticed.
#[test]
fn a_computer_that_the_person_still_has_is_in_again() {
    for (is_quarrel, has_friend) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("quarrel {is_quarrel}, friend {has_friend}");
        let remote = Memory::default();
        let ([mut mine, mut stolen], kit) = some_computers(&remote, ["Mine", "Stolen"]);
        let mut friend = has_friend.then(|| stolen.invite(&remote, "Friend"));
        remove(&mut stolen, &mine);
        stolen.sync(&remote);
        // It has not heard of that yet.
        mine.save("in the meantime");
        if is_quarrel {
            remove(&mut mine, &stolen);
        }
        assert!(mine.sync(&remote).removed);
        assert_eq!(stolen.sync(&remote).removed, is_quarrel);

        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        let mut lost = vec!["Stolen"];
        lost.extend(has_friend.then_some("Friend"));
        let (gone, back) = (ids_of(&recovery, &lost), ids_of(&recovery, &["Mine"]));
        let mut asked = ids_of(&recovery, &["Desk"]);
        asked.extend(gone.clone());
        match is_quarrel {
            true => asked.extend(back.clone()),
            false => assert_eq!(*recovery.removed(), back, "{case}"),
        }
        assert_eq!(*recovery.computers(), asked, "{case}");
        // Without an answer to that, nothing changes for it.
        let without = answers(&gone, &BTreeSet::new());
        assert_eq!(expected(&recovery, &without), ["Desk", "New"], "{case}");
        let answers = answers(&gone, &back);
        let names = ["Desk", "Mine", "New"];
        assert_eq!(expected(&recovery, &answers), names, "{case}");
        new.try_answers(&remote, &mut recovery, &answers).unwrap();
        let mut new = new.computer(recovery);
        assert_eq!(new.names(), names, "{case}");

        // It gets the new key by itself, and what it had saved arrives.
        assert!(!mine.sync(&remote).removed, "{case}");
        let key = current_key(&new);
        assert_eq!(current_key(&mine), key, "{case}");
        new.sync(&remote);
        for computer in [&mine, &new] {
            assert_eq!(computer.names(), names, "{case}");
            let both = BTreeSet::from(["one".into(), "in the meantime".into()]);
            assert_eq!(computer.texts(), both, "{case}");
        }
        for computer in [&mut stolen].into_iter().chain(&mut friend) {
            assert!(computer.sync(&remote).removed, "{case}");
            assert!(computer.opened.ring.get(&key).is_none(), "{case}");
        }
    }
}

/// The desk had removed the phone by mistake, and a stolen computer later. It breaks, and the person
/// wants the phone back. The stolen computer must not come back with it, and neither must a friend
/// of it. Nobody has asked about them, because the answers are only about the phone.
#[test]
fn nobody_else_comes_back_with_a_computer_that_is_in_again() {
    let remote = Memory::default();
    let ([phone, mut stolen], kit) = some_computers(&remote, ["Phone", "Stolen"]);
    let mut desk = Computer::restored(&remote, &kit, "Second desk").unwrap();
    desk.save("before");
    remove(&mut desk, &phone);
    remove(&mut desk, &stolen);
    desk.save("after");
    let friend = SecretKey::generate().public();
    let add = Action::DeviceAdd {
        key: friend.clone(),
        name: "Friend".into(),
    };
    stolen.opened.store.write(|w| w.add(add)).unwrap();
    desk.sync(&remote);
    assert!(stolen.sync(&remote).removed);

    let new = Newcomer::new();
    let mut recovery = new.open(&remote, &kit);
    let gone = ids_of(&recovery, &["Second desk"]);
    let back = ids_of(&recovery, &["Phone"]);
    // Whoever only says that the desk is gone gets nobody back, and loses nothing.
    let without = answers(&gone, &BTreeSet::new());
    assert_eq!(expected(&recovery, &without), ["Desk", "New"]);
    let counts = |answers: &Answers| {
        let after = recovery.preview(answers).unwrap();
        let store = recovery.store().unwrap();
        let mut entries = store.entries();
        entries.all(|entry| {
            let is_change_of_it = entry.op.dev == *gone.first().unwrap();
            !is_change_of_it || after.counts(&entry.id)
        })
    };
    assert!(counts(&without));
    let answers = answers(&gone, &back);
    assert!(
        !counts(&answers),
        "the person can see that something is lost"
    );
    let names = ["Desk", "New", "Phone"];
    assert_eq!(expected(&recovery, &answers), names);
    new.try_answers(&remote, &mut recovery, &answers).unwrap();
    let mut new = new.computer(recovery);
    assert_eq!(new.names(), names);
    assert_eq!(new.texts(), BTreeSet::from(["one".into(), "before".into()]));
    assert!(stolen.sync(&remote).removed);
    assert!(stolen.opened.ring.get(&current_key(&new)).is_none());
    new.sync(&remote);
    let membership = &new.opened.store.state().membership;
    assert!(membership.is_out(&friend.id()) && membership.is_out(stolen.opened.store.me()));
}

/// Two computers have removed the stolen one, and only the laptop has said since when it was stolen.
/// Now the laptop is lost, and the phone has to come back that it had removed by mistake. So nothing
/// counts any more that the laptop did since then. The stolen computer is still out by the other
/// removal, but that one lets everything count that the thief had written.
#[test]
fn nothing_more_counts_of_a_computer_that_stays_out() {
    let remote = Memory::default();
    let names = ["Laptop", "Phone", "Stolen", "Tablet"];
    let ([mut laptop, phone, mut stolen, mut tablet], kit) = some_computers(&remote, names);
    stolen.save("real");
    stolen.sync(&remote);
    laptop.sync(&remote);
    let device = stolen.opened.store.me().clone();
    let last = laptop.opened.store.heads().remove(&device).unwrap();
    stolen.save("bait");
    for computer in [&mut stolen, &mut laptop, &mut tablet] {
        computer.sync(&remote);
    }
    remove(&mut laptop, &phone);
    let since = Action::DeviceRemove { device, last };
    laptop.opened.store.write(|w| w.add(since)).unwrap();
    remove(&mut tablet, &stolen);
    laptop.sync(&remote);
    tablet.sync(&remote);
    let real = BTreeSet::from(["one".into(), "real".into()]);
    assert_eq!(tablet.texts(), real);

    let new = Newcomer::new();
    let mut recovery = new.open(&remote, &kit);
    let gone = ids_of(&recovery, &["Laptop"]);
    let answers = answers(&gone, &ids_of(&recovery, &["Phone"]));
    new.try_answers(&remote, &mut recovery, &answers).unwrap();
    let new = new.computer(recovery);
    assert_eq!(new.names(), ["Desk", "New", "Phone", "Tablet"]);
    assert_eq!(new.texts(), real);
}

/// The one who has shut out a computer is out for good itself. A thief could do that on purpose, so
/// that nobody asks about this computer.
#[test]
fn a_computer_cannot_be_hidden_from_the_person() {
    let remote = Memory::default();
    let ([mut mine, mut stolen], kit) = some_computers(&remote, ["Mine", "Stolen"]);
    let mut friend = stolen.invite(&remote, "Friend");
    remove(&mut friend, &mine);
    friend.sync(&remote);
    stolen.sync(&remote);
    remove(&mut stolen, &friend);
    stolen.sync(&remote);
    assert!(mine.sync(&remote).removed);

    let new = Newcomer::new();
    let mut recovery = new.open(&remote, &kit);
    let back = ids_of(&recovery, &["Mine"]);
    assert!(recovery.removed().is_superset(&back));
    assert_eq!(
        *recovery.computers(),
        ids_of(&recovery, &["Desk", "Stolen"])
    );
    let answers = answers(&ids_of(&recovery, &["Stolen"]), &back);
    new.try_answers(&remote, &mut recovery, &answers).unwrap();
    assert_eq!(new.computer(recovery).names(), ["Desk", "Mine", "New"]);
    assert!(!mine.sync(&remote).removed);
}

/// One computer has removed another, and the person wants to keep both. The rules can't do that, so
/// they hear of it. Nothing was signed, and they can answer something else.
#[test]
fn answers_that_do_not_fit_together_change_nothing() {
    let remote = Memory::default();
    let ([mut laptop, phone], kit) = some_computers(&remote, ["Laptop", "Phone"]);
    remove(&mut laptop, &phone);
    laptop.sync(&remote);
    let new = Newcomer::new();
    let mut recovery = new.open(&remote, &kit);
    let nobody = BTreeSet::new();
    let back = ids_of(&recovery, &["Phone"]);
    let before = remote.files.lock().unwrap().clone();
    let result = new.try_answers(&remote, &mut recovery, &answers(&nobody, &back));
    assert!(
        matches!(result, Err(SetupError::Contradiction)),
        "{result:?}"
    );
    assert_eq!(*remote.files.lock().unwrap(), before);
    let gone = ids_of(&recovery, &["Laptop"]);
    let answers = answers(&gone, &back);
    new.try_answers(&remote, &mut recovery, &answers).unwrap();
    assert_eq!(new.computer(recovery).names(), ["Desk", "New", "Phone"]);
}

/// A computer was removed by one that was removed itself, by somebody who had not heard of that. It
/// is contested, and without an answer it stays that way.
#[test]
fn a_contested_computer_is_only_in_again_if_the_person_says_so() {
    for is_mine in [true, false] {
        let remote = Memory::default();
        let ([mut laptop, mut tablet, phone], kit) =
            some_computers(&remote, ["Laptop", "Tablet", "Phone"]);
        remove(&mut laptop, &phone);
        remove(&mut tablet, &laptop);
        laptop.sync(&remote);
        tablet.sync(&remote);
        let phone = phone.opened.store.me().clone();
        if !is_mine {
            // Nobody asks here, so nothing changes.
            let new = Computer::restored(&remote, &kit, "New").unwrap();
            assert_eq!(new.names(), ["Desk", "New", "Tablet"]);
            assert!(new.opened.store.state().membership.is_contested(&phone));
            continue;
        }
        let new = Newcomer::new();
        let mut recovery = new.open(&remote, &kit);
        assert!(recovery.computers().contains(&phone));
        let answers = answers(&BTreeSet::new(), &BTreeSet::from([phone]));
        new.try_answers(&remote, &mut recovery, &answers).unwrap();
        let new = new.computer(recovery);
        assert_eq!(new.names(), ["Desk", "New", "Phone", "Tablet"]);
    }
}

/// A thief has removed the desk "since last week", and so everybody whom the desk had added since
/// then. The desk is still there.
#[test]
fn whoever_was_shut_out_with_somebody_else_comes_back_with_them() {
    let remote = Memory::default();
    let (mut desk, kit) = Computer::first("Desk");
    desk.sync(&remote);
    let mut stolen = desk.invite(&remote, "Stolen");
    let mut mine = desk.invite(&remote, "Mine");
    mine.save("mine");
    for computer in [&mut mine, &mut desk, &mut stolen] {
        computer.sync(&remote);
    }
    let cut = Action::DeviceRemove {
        device: desk.opened.store.me().clone(),
        last: Heads::new(),
    };
    // The thief needs somebody else who has added them, or they would be out, too.
    let key = stolen.opened.store.key().public();
    let name = "Stolen".to_owned();
    let add = Action::DeviceAdd { key, name };
    mine.opened.store.write(|w| w.add(add)).unwrap();
    mine.sync(&remote);
    stolen.sync(&remote);
    stolen.opened.store.write(|w| w.add(cut)).unwrap();
    stolen.sync(&remote);

    let new = Newcomer::new();
    let mut recovery = new.open(&remote, &kit);
    let gone = ids_of(&recovery, &["Stolen"]);
    let back = ids_of(&recovery, &["Desk", "Mine"]);
    let answers = answers(&gone, &back);
    new.try_answers(&remote, &mut recovery, &answers).unwrap();
    let mut new = new.computer(recovery);
    assert_eq!(new.names(), ["Desk", "Mine", "New"]);
    assert!(!mine.sync(&remote).removed);
    new.sync(&remote);
    assert_eq!(new.texts(), BTreeSet::from(["mine".into()]));
}
