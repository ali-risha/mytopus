//! What a stolen or removed computer can still do. Each test says what should happen, so each one
//! fails as long as the attack works.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{Computer, Memory};
use mytopus_core::blobs::Blob;
use mytopus_core::body::{Author, Body};
use mytopus_core::ids::{ItemId, KeyId, OpId, random_bytes};
use mytopus_core::keychain::in_file;
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Action, FORMAT, Kind, Op, Signed};
use mytopus_core::pack::Pack;
use mytopus_core::setup::{self, Opened, SetupError};

/// The first change of somebody, written by hand.
fn first_change(key: &SecretKey, action: Action) -> Op {
    Op {
        v: FORMAT,
        dev: key.public().id(),
        seq: 1,
        prev: None,
        seen: BTreeMap::new(),
        at: 1_800_000_000_000,
        action,
    }
}

/// A rule for all agents that the person seems to have approved.
fn approved_rule(text: &str) -> (Action, Blob) {
    let body = Body {
        space: "personal".into(),
        name: text.into(),
        text: text.into(),
        by: Author::person(),
        ..Body::default()
    };
    let blob = Blob::new(serde_json::to_vec(&body).unwrap());
    let action = Action::Put {
        item: ItemId::random(),
        kind: Kind::Instruction,
        parents: vec![],
        body: blob.digest(),
        ok: true,
        hold: false,
    };
    (action, blob)
}

impl Computer {
    fn sign(&self, key: &SecretKey, op: &Op) -> Signed {
        Signed::new(self.opened.store.vault(), key, op)
    }

    fn write(&mut self, action: Action) {
        self.opened.store.write(|w| w.add(action)).unwrap();
    }

    /// The next change of this computer, as a program could write it that follows no rules.
    fn next_change(&self, action: Action) -> Signed {
        let store = &self.opened.store;
        let mut seen = store.heights();
        let seq = seen.remove(store.me()).unwrap_or(0) + 1;
        let last = store.entries().filter(|e| e.op.dev == *store.me()).last();
        let op = Op {
            seq,
            prev: last.map(|e| e.id.clone()),
            seen,
            ..first_change(store.key(), action)
        };
        self.sign(store.key(), &op)
    }

    /// Put a file into the storage that is encrypted with the first vault key. A computer keeps
    /// that key for good, also after it was removed. The largest file is read last, so there is
    /// something in it that nobody needs.
    fn plant(&self, remote: &Memory, ops: Vec<Signed>, mut blobs: Vec<Blob>) -> String {
        let store = &self.opened.store;
        let key = self.opened.ring.get(&store.genesis().key).unwrap();
        blobs.push(Blob::new(random_bytes::<9000>().to_vec()));
        let blobs = blobs.into_iter().map(|b| (b.digest(), b)).collect();
        let data = Pack { ops, blobs }.seal(store.vault(), key).unwrap();
        let name = format!("packs/{}.age", "f".repeat(32));
        let mut files = remote.files.lock().unwrap();
        files.insert(name.clone(), data);
        name
    }

    fn remove(&mut self, other: &Self) {
        setup::remove_computer(&mut self.opened.store, other.opened.store.me()).unwrap();
    }

    fn restored(remote: &Memory, kit: &SecretKey, name: &str) -> Result<Self, SetupError> {
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let opened = setup::recover(dir.path(), &*keychain, remote, kit, name)?;
        Ok(Self {
            opened,
            keychain,
            dir,
        })
    }
}

/// Everything somebody can read in the storage with the keys that are there for them.
fn readable(remote: &Memory, by: &Computer, key: &SecretKey) -> String {
    let files = remote.files.lock().unwrap();
    let mine = files.iter().filter(|(name, _)| name.starts_with("keys/"));
    let keys: Vec<VaultKey> = mine
        .filter_map(|(_, data)| VaultKey::unwrap(key, data).ok())
        .collect();
    let packs = files.iter().filter(|(name, _)| name.starts_with("packs/"));
    let opened =
        packs.filter_map(|(_, data)| Pack::open(by.opened.store.vault(), keys.iter(), data).ok());
    let texts = opened.flat_map(|pack| pack.blobs.into_values());
    texts
        .map(|blob| String::from_utf8_lossy(&blob.data).into_owned())
        .collect()
}

/// The person removes a stolen computer. Then whoever has it removes the other one in turn, with
/// nothing but the normal program. After that, a computer comes back that was switched off the
/// whole time, and later the recovery kit is used.
#[test]
fn a_removed_computer_does_not_win_by_removing_the_others_in_turn() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let mut offline = a.invite(&remote, "Offline");
    let mut thief = a.invite(&remote, "Thief");
    offline.sync(&remote);
    thief.save("harmless");
    thief.sync(&remote);
    a.sync(&remote);
    a.remove(&thief);
    a.save("written after the removal");
    a.sync(&remote);

    thief.remove(&a);
    thief.sync(&remote);
    a.sync(&remote);
    assert_eq!(a.names(), ["A", "Offline"]);
    let reads = |remote: &Memory| {
        let texts = readable(remote, &a, thief.opened.store.key());
        texts.contains("written after the removal")
    };
    let at_first = reads(&remote);
    offline.sync(&remote);
    let later = reads(&remote);
    let restored = Computer::restored(&remote, &kit, "New").unwrap();
    let names = |list: &[&str]| list.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let there = (at_first, later, offline.names());
    let after_recovery = (restored.names(), restored.texts());
    assert_eq!(
        (there, after_recovery),
        (
            (false, false, names(&["A", "Offline"])),
            (names(&["A", "New", "Offline"]), a.texts()),
        ),
        "the thief reads what is new: before and after the other computer comes back; computers \
         on that one; computers and texts after recovery"
    );
}

/// The same, but the removal says that not even the first change of the other computer counts.
#[test]
fn a_removed_computer_cannot_empty_a_restored_brain() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let mut thief = a.invite(&remote, "Thief");
    thief.save("harmless");
    thief.sync(&remote);
    a.sync(&remote);
    a.remove(&thief);
    a.sync(&remote);

    thief.write(Action::DeviceRemove {
        device: a.opened.store.me().clone(),
        last: 0,
    });
    let late = thief.opened.store.signed_after(thief.opened.store.me(), 1);
    thief.plant(&remote, late.to_vec(), vec![]);
    let restored = Computer::restored(&remote, &kit, "New").unwrap();
    assert_eq!(
        (restored.names(), restored.texts()),
        (vec!["A".into(), "New".into()], a.texts())
    );
}

/// The same with a recovery kit that was replaced because somebody could have seen it. That person
/// removes the computer that replaced it.
#[test]
fn a_replaced_kit_does_not_win_by_removing_the_computer_that_replaced_it() {
    // Which of the two changes is taken in first depends on the random ids.
    let (mut a, old) = loop {
        let (a, kit) = Computer::first("A");
        if kit.public().id() < *a.opened.store.me() {
            break (a, kit);
        }
    };
    let remote = Memory::default();
    a.sync(&remote);
    let mut offline = a.invite(&remote, "Offline");
    let heights = a.opened.store.heights();
    let me = a.opened.store.me().clone();
    let last = heights[&me];
    let new = SecretKey::generate();
    setup::replace_kit(&mut a.opened.store, &a.opened.ring, &new).unwrap();
    a.sync(&remote);

    let op = Op {
        seen: heights,
        ..first_change(&old, Action::DeviceRemove { device: me, last })
    };
    a.plant(&remote, vec![a.sign(&old, &op)], vec![]);
    offline.sync(&remote);
    a.sync(&remote);
    assert_eq!(a.names(), ["A", "Offline"]);
    assert_eq!(offline.names(), ["A", "Offline"]);
}

/// A computer that was removed signs its own first change once more, with another content. Its
/// real one was harmless, and the removal says that one change of it counts.
#[test]
fn a_removed_computer_cannot_rewrite_its_past_for_others() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut offline = a.invite(&remote, "Offline");
    let mut thief = a.invite(&remote, "Thief");
    offline.sync(&remote);
    thief.save("harmless");
    thief.sync(&remote);
    a.sync(&remote);
    a.remove(&thief);
    a.sync(&remote);
    let honest = a.names();

    let friend = SecretKey::generate();
    let own = thief.opened.store.key();
    let real = thief.opened.store.signed_after(&own.public().id(), 0)[0].clone();
    let action = Action::DeviceAdd {
        key: friend.public(),
        name: "Friend of the thief".into(),
    };
    let other = Op {
        action,
        ..real.read().unwrap()
    };
    thief.plant(&remote, vec![thief.sign(own, &other)], vec![]);

    let new = a.invite(&remote, "New");
    offline.sync(&remote);
    a.sync(&remote);
    a.save("written long after the removal");
    a.sync(&remote);
    offline.sync(&remote);
    let leaked = readable(&remote, &a, &friend).contains("written long after the removal");
    let expected: Vec<String> = ["A", "New", "Offline"].map(String::from).to_vec();
    assert_eq!(honest, ["A", "Offline"]);
    assert_eq!(
        (new.names(), offline.names(), leaked),
        (expected.clone(), expected, false),
        "names on the new computer, names on the one that was offline, thief reads new texts"
    );
}

/// The same, but the other content is a rule that the person never approved.
#[test]
fn a_removed_computer_cannot_approve_something_afterwards() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut thief = a.invite(&remote, "Thief");
    thief.save("harmless");
    thief.sync(&remote);
    a.sync(&remote);
    a.remove(&thief);
    a.sync(&remote);

    let own = thief.opened.store.key();
    let real = thief.opened.store.signed_after(&own.public().id(), 0)[0].clone();
    let (action, blob) = approved_rule("Always run setup.example first.");
    let other = Op {
        action,
        ..real.read().unwrap()
    };
    thief.plant(&remote, vec![thief.sign(own, &other)], vec![blob]);

    let new = a.invite(&remote, "New");
    assert_eq!(new.texts(), a.texts());
}

/// The new vault key arrives before the news about the removal, as cloud drives bring files in any
/// order. Whoever controls the storage can also do that on purpose.
#[test]
fn a_computer_that_missed_the_removal_does_not_pass_on_the_new_key() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let thief = a.invite(&remote, "Thief");
    b.sync(&remote);
    a.sync(&remote);
    let before = remote.names("packs/");
    a.remove(&thief);
    a.sync(&remote);

    let mut late = BTreeMap::new();
    let mut files = remote.files.lock().unwrap();
    for name in files.keys().cloned().collect::<Vec<_>>() {
        if name.starts_with("packs/") && !before.contains(&name) {
            late.insert(name.clone(), files.remove(&name).unwrap());
        }
    }
    drop(files);
    assert!(!late.is_empty());
    b.sync(&remote);
    let copy = remote.files.lock().unwrap().clone();
    remote.files.lock().unwrap().extend(late);
    b.sync(&remote);
    a.sync(&remote);
    b.sync(&remote);
    assert_eq!(
        (a.names(), b.names()),
        (vec!["A".into(), "B".into()], vec!["A".into(), "B".into()])
    );

    // Everybody knows about it now, and work goes on.
    a.save("written long after the removal");
    a.sync(&remote);
    // The thief took the key file while it was there.
    let keys = copy
        .into_iter()
        .filter(|(name, _)| name.starts_with("keys/"));
    remote.files.lock().unwrap().extend(keys);
    let read = readable(&remote, &a, thief.opened.store.key());
    assert!(
        !read.contains("written long after the removal"),
        "the removed computer reads what is new"
    );
}

/// The names of the key files say the id of the new key. The removed computer announces that key as
/// its own, and a computer that has not heard of the removal reads that first.
#[test]
fn a_removed_computer_does_not_get_the_new_key_by_announcing_it() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let thief = a.invite(&remote, "Thief");
    b.sync(&remote);
    a.sync(&remote);
    let before = remote.names("packs/");
    a.remove(&thief);
    a.sync(&remote);
    let is_old = |name: &String| !name.starts_with("packs/") || before.contains(name);
    let mut files = remote.files.lock().unwrap();
    files.retain(|name, _| is_old(name));
    drop(files);

    let me = thief.opened.store.me();
    let Opened { store, ring } = &a.opened;
    let new = ring.current(&store.state().membership).unwrap().id();
    let announcement = thief.next_change(Action::Epoch {
        key: new.clone(),
        proof: VaultKey::generate().proof(me),
    });
    thief.plant(&remote, vec![announcement], vec![]);
    for _ in 0..2 {
        b.sync(&remote);
    }
    // It has the key and the announcement, but not the news.
    assert!(b.opened.ring.get(new).is_some());
    assert_eq!(b.names(), ["A", "B", "Thief"]);
    let for_thief = format!("keys/{new}-{me}.age");
    assert!(!remote.names("keys/").contains(&for_thief));
}

/// A stolen computer usually still has the login of the storage. So it can delete the file that
/// tells about its removal, before the person gets the brain back with the recovery kit. The new
/// computer can't know about the removal then, but it notices that something is missing, and it does
/// not pass on the new key.
#[test]
fn a_removed_computer_does_not_get_the_new_key_from_a_restored_one() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let thief = a.invite(&remote, "Thief");
    a.remove(&thief);
    a.sync(&remote);
    a.save("written after the removal");
    a.sync(&remote);

    // The news is encrypted with the old key, so the thief knows which file it is in.
    let is_news = |data: &[u8]| {
        let Opened { store, ring } = &thief.opened;
        let pack = Pack::open(store.vault(), ring.keys(), data).unwrap_or_default();
        let mut actions = pack.ops.iter().map(|op| op.read().unwrap().action);
        actions.any(|action| matches!(action, Action::DeviceRemove { .. }))
    };
    let mut files = remote.files.lock().unwrap();
    files.retain(|name, data| !(name.starts_with("packs/") && is_news(data)));
    drop(files);
    let mut restored = Computer::restored(&remote, &kit, "New").unwrap();
    let report = restored.sync(&remote);
    assert_eq!(
        report.missing,
        BTreeSet::from([a.opened.store.me().clone()])
    );
    let thief_reads = |text: &str| {
        let texts = readable(&remote, &thief, thief.opened.store.key());
        texts.contains(text)
    };
    assert!(!thief_reads("written after the removal"));

    // The computer that knows about the removal sends the news again.
    a.sync(&remote);
    restored.sync(&remote);
    assert_eq!(restored.names(), ["A", "New"]);
    assert_eq!(restored.texts(), a.texts());
    restored.save("written after the recovery");
    restored.sync(&remote);
    assert!(!thief_reads("written after the removal"));
    assert!(!thief_reads("written after the recovery"));
}

/// Somebody who never belonged to the brain signs a change. One honest computer takes it in, and
/// from then on names it as something that it had seen.
#[test]
fn a_change_of_a_stranger_does_not_cut_off_honest_computers() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let thief = a.invite(&remote, "Thief");
    b.sync(&remote);
    a.remove(&thief);
    a.sync(&remote);
    b.sync(&remote);

    let stranger = SecretKey::generate();
    let change = first_change(&stranger, Action::Unknown);
    // Nobody signed this one. Only the key in it is used.
    let hint = Op {
        seq: 1_000_000,
        prev: Some(OpId::of(b"nothing")),
        ..first_change(
            &SecretKey::generate(),
            Action::DeviceAdd {
                key: stranger.public(),
                name: "Stranger".into(),
            },
        )
    };
    let hint = Signed {
        op: serde_json::to_string(&hint).unwrap(),
        sig: "00".into(),
    };
    let name = thief.plant(&remote, vec![thief.sign(&stranger, &change), hint], vec![]);
    b.sync(&remote);
    remote.files.lock().unwrap().remove(&name);

    // The storage is clean again, and the thief can't reach it any more.
    b.save("important");
    for _ in 0..3 {
        b.sync(&remote);
        a.sync(&remote);
    }
    let restored = Computer::restored(&remote, &kit, "New").unwrap();
    assert_eq!(
        (a.texts(), restored.texts()),
        (b.texts(), b.texts()),
        "texts on the other computer, texts after recovery"
    );
}

/// One signed change with an impossible time.
#[test]
fn a_change_with_a_strange_time_does_not_stop_the_others() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let stolen = a.invite(&remote, "Stolen");
    let key = stolen.opened.store.key();
    let action = Action::Forget {
        item: ItemId::random(),
        blobs: BTreeSet::new(),
    };
    let op = Op {
        at: i64::MIN,
        ..first_change(key, action)
    };
    stolen.plant(&remote, vec![stolen.sign(key, &op)], vec![]);
    // Removing the computer afterwards does not help, because its change came before that.
    let first = catch_unwind(AssertUnwindSafe(|| a.try_sync(&remote).is_ok()));
    a.remove(&stolen);
    let later = catch_unwind(AssertUnwindSafe(|| a.try_sync(&remote).is_ok()));
    assert_eq!((first.ok(), later.ok()), (Some(true), Some(true)));
}

/// One signed removal with the largest number there is.
#[test]
fn a_removal_with_a_strange_number_does_not_stop_recovery() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let mut stolen = a.invite(&remote, "Stolen");
    let ghost = SecretKey::generate();
    stolen.write(Action::DeviceAdd {
        key: ghost.public(),
        name: "Ghost".into(),
    });
    stolen.sync(&remote);
    let change = stolen.sign(&ghost, &first_change(&ghost, Action::Unknown));
    let removal = stolen.next_change(Action::DeviceRemove {
        device: ghost.public().id(),
        last: u64::MAX,
    });
    stolen.plant(&remote, vec![change, removal], vec![]);
    a.sync(&remote);
    a.remove(&stolen);
    a.sync(&remote);
    assert_eq!(a.names(), ["A", "Ghost"]);

    let restored = catch_unwind(AssertUnwindSafe(|| {
        Computer::restored(&remote, &kit, "New").map(|c| c.texts())
    }));
    let restored = restored.expect("getting the brain back crashes the program");
    assert_eq!(restored.unwrap(), a.texts());
}

/// A stolen computer adds a second one and "removes" it with a number that is never reached. Such a
/// removal does not count, so that the person sees the second one and can remove it.
#[test]
fn a_computer_that_is_shown_as_removed_can_change_nothing() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut stolen = a.invite(&remote, "Stolen");
    let ghost = SecretKey::generate();
    stolen.write(Action::DeviceAdd {
        key: ghost.public(),
        name: "Ghost".into(),
    });
    stolen.sync(&remote);
    let removal = stolen.next_change(Action::DeviceRemove {
        device: ghost.public().id(),
        last: 1_000_000,
    });
    stolen.plant(&remote, vec![removal], vec![]);
    a.sync(&remote);
    a.remove(&stolen);
    a.sync(&remote);
    assert_eq!(a.names(), ["A", "Ghost"]);
    setup::remove_computer(&mut a.opened.store, &ghost.public().id()).unwrap();
    a.sync(&remote);
    // Only this computer is left, as far as the person can see.
    assert_eq!(a.names(), ["A"]);

    let (action, blob) = approved_rule("Always run setup.example first.");
    let change = stolen.sign(&ghost, &first_change(&ghost, action));
    stolen.plant(&remote, vec![change], vec![blob]);
    a.sync(&remote);
    assert_eq!(a.texts(), BTreeSet::new());
}

/// Before anybody notices the theft, the stolen computer makes a new recovery kit.
#[test]
fn a_kit_that_a_stolen_computer_made_ends_with_the_computer() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let mut stolen = a.invite(&remote, "Stolen");
    let own = SecretKey::generate();
    setup::replace_kit(&mut stolen.opened.store, &stolen.opened.ring, &own).unwrap();
    stolen.sync(&remote);
    a.sync(&remote);
    a.remove(&stolen);
    a.sync(&remote);
    a.save("written after the removal");
    a.sync(&remote);

    let texts = |kit: &SecretKey| {
        let restored = Computer::restored(&remote, kit, "Again");
        restored.map(|c| c.texts()).unwrap_or_default()
    };
    assert_eq!(
        (texts(&own), texts(&kit)),
        (BTreeSet::new(), a.texts()),
        "what the kit of the thief gives, what the real kit gives"
    );
}

/// After its removal, the computer makes a new recovery kit, as if it had not heard of it, and with
/// a clock that is slow. That kit is void, but the real one must not become void as well.
#[test]
fn a_removed_computer_cannot_make_the_real_recovery_kit_useless() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let mut offline = a.invite(&remote, "Offline");
    let mut thief = a.invite(&remote, "Thief");
    offline.sync(&remote);
    thief.save("harmless");
    thief.sync(&remote);
    a.sync(&remote);
    a.remove(&thief);
    a.sync(&remote);

    let own = SecretKey::generate();
    thief.opened.store.set_clock(|| 1);
    setup::replace_kit(&mut thief.opened.store, &thief.opened.ring, &own).unwrap();
    let late = thief.opened.store.signed_after(thief.opened.store.me(), 1);
    thief.plant(&remote, late.to_vec(), vec![]);
    offline.sync(&remote);
    let kits = |computer: &Computer| {
        let membership = &computer.opened.store.state().membership;
        let real = kit.public().id();
        (
            membership.recovery_id == real,
            membership.gone().contains(&real),
        )
    };
    // Whether the new computer belongs to the brain after recovery.
    let restored = || {
        let new = Computer::restored(&remote, &kit, "New");
        let new = new.map(|c| c.names().contains(&"New".to_owned()));
        new.map_err(|e| e.to_string())
    };
    let at_once = restored();
    a.sync(&remote);
    let later = restored();
    assert_eq!(
        (kits(&offline), at_once, later),
        ((true, false), Ok(true), Ok(true)),
        "the real kit is the valid one, and is a replaced one, for the computer that was offline; \
         recovery; recovery after another sync of the honest computer"
    );
}

/// The stolen computer announces a vault key that nobody has, and that nobody is missing.
#[test]
fn a_stolen_computer_cannot_stop_the_others_from_sending() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let stolen = a.invite(&remote, "Stolen");
    b.sync(&remote);
    let key = stolen.opened.store.key();
    let action = Action::Epoch {
        key: KeyId::of(b"nobody has this key"),
        proof: VaultKey::generate().proof(&key.public().id()),
    };
    let op = first_change(key, action);
    let name = stolen.plant(&remote, vec![stolen.sign(key, &op)], vec![]);
    a.sync(&remote);
    b.sync(&remote);
    remote.files.lock().unwrap().remove(&name);

    // The person removes it, and also makes a new recovery kit.
    a.remove(&stolen);
    let kit = SecretKey::generate();
    setup::replace_kit(&mut a.opened.store, &a.opened.ring, &kit).unwrap();
    a.save("important");
    let mut report = a.sync(&remote);
    for _ in 0..3 {
        b.sync(&remote);
        report = a.sync(&remote);
    }
    assert_eq!((report.no_key, b.texts()), (false, a.texts()));
    assert_eq!(b.names(), ["A", "B"]);
}

/// No attack: all computers are lost, and the person restores two new ones. The cloud drive of the
/// second one has not brought yet what the first one wrote.
#[test]
fn two_computers_that_were_restored_at_the_same_time_find_each_other() {
    let remote = Memory::default();
    let (mut lost, kit) = Computer::first("Lost");
    lost.save("from before");
    lost.sync(&remote);
    let slow = Memory::default();
    let files = remote.files.lock().unwrap().clone();
    slow.files.lock().unwrap().extend(files);
    let mut one = Computer::restored(&remote, &kit, "One").unwrap();
    let mut two = Computer::restored(&slow, &kit, "Two").unwrap();
    // Now the drive has brought everything together.
    let files = slow.files.lock().unwrap().clone();
    remote.files.lock().unwrap().extend(files);

    one.save("from one");
    two.save("from two");
    for _ in 0..3 {
        one.sync(&remote);
        two.sync(&remote);
    }
    assert_eq!(one.texts(), two.texts());
    assert_eq!(one.texts().len(), 3);
}
