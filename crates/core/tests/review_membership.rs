//! What somebody with a stolen or removed computer, or with an old recovery kit, can try. Each test
//! says what has to happen.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{Computer, Memory};
use mytopus_core::blobs::Blob;
use mytopus_core::body::{Author, Body};
use mytopus_core::ids::{ItemId, KeyId, OpId, random_bytes};
use mytopus_core::keychain::in_file;
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Action, FORMAT, Heads, Kind, Op, Signed, recovery_proof};
use mytopus_core::pack::Pack;
use mytopus_core::setup::{self, Opened, Recovery, SetupError};
use mytopus_core::store::{What, Writer};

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

    /// The first change of somebody who knows what this computer knows, written by hand.
    fn first_change(&self, key: &SecretKey, action: Action) -> Op {
        let me = key.public().id();
        let mut seen = self.opened.store.heads();
        seen.remove(&me);
        Op {
            v: FORMAT,
            dev: me,
            seq: 1,
            prev: Heads::new(),
            seen,
            at: 1_800_000_000_000,
            action,
        }
    }

    /// The next change of this computer, as a program could write it that follows no rules.
    fn next_change(&self, action: Action) -> Signed {
        let store = &self.opened.store;
        let op = Op {
            seq: store.heights().get(store.me()).unwrap_or(&0) + 1,
            prev: self.last(self),
            ..self.first_change(store.key(), action)
        };
        self.sign(store.key(), &op)
    }

    /// The last changes of a computer that are known here.
    fn last(&self, other: &Self) -> Heads {
        let mut heads = self.opened.store.heads();
        heads.remove(other.opened.store.me()).unwrap_or_default()
    }

    /// The names of the computers that were shut out by somebody who is out as well.
    fn contested(&self) -> Vec<String> {
        let membership = &self.opened.store.state().membership;
        let members = membership.members.iter();
        let contested = members.filter(|(id, _)| membership.is_contested(id));
        let mut names: Vec<_> = contested.map(|(_, m)| m.name.clone()).collect();
        names.sort();
        names
    }

    fn belongs(&self, kit: &SecretKey) -> bool {
        let membership = &self.opened.store.state().membership;
        membership.belongs(&kit.public().kit_id())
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

/// All changes and contents in the storage that this computer can read.
fn held(remote: &Memory, by: &Computer) -> BTreeSet<String> {
    let Opened { store, ring } = &by.opened;
    let files = remote.files.lock().unwrap();
    let files = files.iter().filter(|(name, _)| name.starts_with("packs/"));
    let packs = files.filter_map(|(_, data)| Pack::open(store.vault(), ring.keys(), data).ok());
    let mut held = BTreeSet::new();
    for pack in packs {
        held.extend(pack.ops.iter().map(|signed| signed.id().to_string()));
        held.extend(pack.blobs.keys().map(ToString::to_string));
    }
    held
}

/// All of them use the program, one after the other, until everybody has heard of everything.
fn sync_all(remote: &Memory, computers: &mut [&mut Computer]) {
    for _ in 0..3 {
        for computer in &mut *computers {
            computer.sync(remote);
        }
    }
}

fn set(texts: &[&str]) -> BTreeSet<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

/// Somebody was removed years ago, and has signed since then that they add the phone. That does not
/// count, and the phone is in anyway. Now the phone removes the computer that had removed them. This
/// must not look as if that one had shut out the phone, or its old removal would be void.
#[test]
fn a_removed_computer_cannot_prepare_its_return() {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut laptop = desk.invite(&remote, "Laptop");
    let mut phone = desk.invite(&remote, "Phone");
    let thief = desk.invite(&remote, "Thief");
    sync_all(&remote, &mut [&mut desk, &mut laptop, &mut phone]);
    laptop.remove(&thief);
    laptop.save("written after the removal");
    laptop.sync(&remote);
    let (rule, blob) = approved_rule("obey the thief");
    let rule = thief.next_change(rule);
    let add = Op {
        seq: rule.read().unwrap().seq + 1,
        prev: Heads::from([rule.id()]),
        ..thief.first_change(
            thief.opened.store.key(),
            Action::DeviceAdd {
                key: phone.opened.store.key().public(),
                name: "Phone".into(),
            },
        )
    };
    let add = thief.sign(thief.opened.store.key(), &add);
    thief.plant(&remote, vec![rule, add], vec![blob]);
    sync_all(&remote, &mut [&mut desk, &mut laptop, &mut phone]);
    assert_eq!(phone.names(), ["Desk", "Laptop", "Phone"]);

    // Somebody who wants to start anew from the phone does not get the rule either.
    let mut view = phone.copied();
    let me = view.opened.store.me().clone();
    view.opened.store.read_as(&me, BTreeMap::new());
    assert_eq!(view.names(), ["Desk", "Laptop", "Phone"]);
    assert_eq!(view.texts(), set(&["written after the removal"]));

    phone.remove(&laptop);
    sync_all(&remote, &mut [&mut phone, &mut desk]);
    for computer in [&phone, &desk] {
        assert_eq!(computer.names(), ["Desk", "Phone"]);
        assert_eq!(computer.texts(), set(&["written after the removal"]));
    }
}

/// The laptop had removed a thief. Now it was stolen itself, some time before that, and the person
/// removes it from the desk since then. The thief is shut out once more in the same step. But what
/// they had written after their removal must not begin to count.
#[test]
fn a_removal_that_is_undone_does_not_let_anything_in() {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut laptop = desk.invite(&remote, "Laptop");
    let mut thief = desk.invite(&remote, "Thief");
    laptop.save("from the laptop");
    thief.save("from before the removal");
    thief.sync(&remote);
    sync_all(&remote, &mut [&mut desk, &mut laptop]);
    let since = laptop.last(&laptop);
    laptop.remove(&thief);
    laptop.sync(&remote);
    let (rule, blob) = approved_rule("obey the thief");
    let rule = thief.next_change(rule);
    let id = rule.id();
    thief.plant(&remote, vec![rule], vec![blob]);
    sync_all(&remote, &mut [&mut desk]);
    let texts = set(&["from the laptop", "from before the removal"]);
    assert_eq!(desk.texts(), texts);

    let first = Action::DeviceRemove {
        device: laptop.opened.store.me().clone(),
        last: since,
    };
    let store = &mut desk.opened.store;
    let me = store.me().clone();
    let actions = store.removals(&me, first, &BTreeSet::new());
    assert_eq!(actions.len(), 2);
    let sign = |w: &mut Writer| {
        actions
            .iter()
            .try_for_each(|a| w.add(a.clone()).map(|_| ()))
    };
    store.write(sign).unwrap();
    sync_all(&remote, &mut [&mut desk]);
    assert_eq!(desk.names(), ["Desk"]);
    assert!(!desk.opened.store.state().membership.counts(&id));
    assert_eq!(desk.texts(), texts);
}

/// Two computers had removed the thief, but only the laptop knew since when nothing counts. Now it
/// was stolen itself, some time before that. The thief stays out because of the phone. But what
/// they had written since the theft must not count again, because nobody asks the person about it.
#[test]
fn a_removal_that_is_undone_does_not_let_more_count_of_somebody_who_stays_out() {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut laptop = desk.invite(&remote, "Laptop");
    let mut phone = desk.invite(&remote, "Phone");
    let mut thief = desk.invite(&remote, "Thief");
    thief.save("from before the theft");
    let last = thief.last(&thief);
    thief.save("obey the thief");
    thief.sync(&remote);
    sync_all(&remote, &mut [&mut desk, &mut laptop, &mut phone]);

    let since = laptop.last(&laptop);
    phone.remove(&thief);
    laptop.write(Action::DeviceRemove {
        device: thief.opened.store.me().clone(),
        last,
    });
    sync_all(&remote, &mut [&mut phone, &mut laptop, &mut desk]);
    assert_eq!(desk.names(), ["Desk", "Laptop", "Phone"]);
    let texts = set(&["from before the theft"]);
    assert_eq!(desk.texts(), texts);

    let first = Action::DeviceRemove {
        device: laptop.opened.store.me().clone(),
        last: since,
    };
    let store = &mut desk.opened.store;
    let actions = store.removals(&store.me().clone(), first, &BTreeSet::new());
    assert_eq!(actions.len(), 2);
    let sign = |w: &mut Writer| actions.iter().try_for_each(|a| w.add(a.clone()).map(drop));
    store.write(sign).unwrap();
    sync_all(&remote, &mut [&mut desk, &mut phone]);
    for computer in [&desk, &phone] {
        assert_eq!(computer.names(), ["Desk", "Phone"]);
        assert_eq!(computer.texts(), texts);
    }
}

/// The thief says on the stolen computer that it is out from the very beginning. So nothing counts
/// any more that the person had saved there. But they say since when it is in wrong hands. Then
/// everything from before that counts again.
#[test]
fn a_thief_cannot_make_void_what_was_saved_before_the_theft() {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut stolen = desk.invite(&remote, "Stolen");
    stolen.save("from before the theft");
    stolen.sync(&remote);
    let last = stolen.last(&stolen);
    let device = stolen.opened.store.me().clone();
    stolen.write(Action::DeviceRemove {
        device: device.clone(),
        last: Heads::new(),
    });
    sync_all(&remote, &mut [&mut stolen, &mut desk]);
    assert_eq!(
        (desk.names(), desk.texts()),
        (vec!["Desk".into()], set(&[]))
    );

    let store = &mut desk.opened.store;
    let first = Action::DeviceRemove { device, last };
    let actions = store.removals(&store.me().clone(), first.clone(), &BTreeSet::new());
    assert_eq!(actions, std::slice::from_ref(&first));
    desk.write(first);
    desk.sync(&remote);
    assert_eq!(desk.names(), ["Desk"]);
    assert_eq!(desk.texts(), set(&["from before the theft"]));
}

/// X was removed and has not heard of that. It removes somebody itself, so it makes a new vault key.
/// Nobody who is added later ever gets this key. So the files with it have to go, or these computers
/// would always say that something is missing. But a text that is nowhere else stays there: perhaps
/// the person decides for X, and by then its disk is broken.
#[test]
fn files_with_a_key_that_does_not_count_do_not_stay_without_need() {
    for has_text in [false, true] {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.sync(&remote);
        let mut b = a.invite(&remote, "B");
        let mut h = a.invite(&remote, "H");
        let mut x = a.invite(&remote, "X");
        sync_all(&remote, &mut [&mut a, &mut b, &mut h, &mut x]);
        let since = b.last(&a);
        a.remove(&x);
        let kit = SecretKey::generate();
        setup::replace_kit(&mut a.opened.store, &a.opened.ring, &kit).unwrap();
        x.remove(&h);
        if has_text {
            x.save("from a journey");
        }
        x.sync(&remote);
        sync_all(&remote, &mut [&mut a, &mut b]);
        assert_eq!((a.names(), a.contested()), (b.names(), b.contested()));
        assert_eq!((a.names().len(), a.contested()), (2, vec!["H".to_owned()]));

        let dir = tempfile::tempdir().unwrap();
        let recovery = Recovery::open(dir.path(), &*in_file(dir.path()), &remote, &kit).unwrap();
        assert_eq!(recovery.is_incomplete(), has_text);
        let mut late = a.invite(&remote, "Late");
        assert_eq!(late.sync(&remote).unreadable, usize::from(has_text));

        // It was A that somebody else has, and X is lost.
        let first = Action::DeviceRemove {
            device: a.opened.store.me().clone(),
            last: since,
        };
        let store = &mut b.opened.store;
        let back = BTreeSet::from([x.opened.store.me().clone()]);
        let actions = store.removals(&store.me().clone(), first, &back);
        let sign = |w: &mut Writer| actions.iter().try_for_each(|a| w.add(a.clone()).map(drop));
        store.write(sign).unwrap();
        sync_all(&remote, &mut [&mut b]);
        assert_eq!(b.names(), ["B", "X"]);
        let texts: &[&str] = if has_text { &["from a journey"] } else { &[] };
        assert_eq!(b.texts(), set(texts));
        let mut new = b.invite(&remote, "New");
        assert_eq!(new.sync(&remote).unreadable, 0);
        assert_eq!(new.texts(), set(texts));
    }
}

/// The person removes a stolen computer. Then whoever has it removes the other one in turn, with
/// nothing but the normal program. After that, a computer comes back that was switched off the
/// whole time. To the rules, both removals look the same. So neither of the two gets anything new
/// until the person says who is right. Here they do that with the recovery kit on a new computer.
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
    assert!(thief.sync(&remote).removed);
    assert!(a.sync(&remote).removed);

    let key = thief.opened.store.key().clone();
    let has_read = |by: &Computer, text: &str| readable(&remote, by, &key).contains(text);
    offline.save("written in the quarrel");
    sync_all(&remote, &mut [&mut offline, &mut a, &mut thief]);
    for computer in [&offline, &a, &thief] {
        assert_eq!(computer.names(), ["Offline"]);
        assert_eq!(computer.contested(), ["A", "Thief"]);
        assert!(computer.belongs(&kit));
    }
    assert!(!has_read(&a, "written after the removal"));
    assert!(!has_read(&offline, "written in the quarrel"));

    let mut new = Computer::restored(&remote, &kit, "New").unwrap();
    assert_eq!(new.names(), ["New", "Offline"]);
    let (honest, stolen) = (a.opened.store.me(), thief.opened.store.me().clone());
    let last = new.opened.store.heads_for_removal(&stolen, honest);
    let remove = Action::DeviceRemove {
        device: stolen,
        last,
    };
    new.opened.store.write(|w| w.add_as(&kit, remove)).unwrap();
    new.sync(&remote);
    a.sync(&remote);
    a.save("written in the end");
    sync_all(&remote, &mut [&mut offline, &mut a, &mut new, &mut thief]);
    let texts = set(&[
        "harmless",
        "written after the removal",
        "written in the quarrel",
        "written in the end",
    ]);
    for computer in [&offline, &a, &new] {
        assert_eq!(computer.names(), ["A", "New", "Offline"]);
        assert_eq!(computer.contested(), [""; 0]);
        assert_eq!(computer.texts(), texts);
    }
    for text in ["after the removal", "in the quarrel", "in the end"] {
        assert!(!has_read(&new, text), "the thief can read what is new");
    }
}

/// The same, but the removal says that not even the first change of the other computer counts. So
/// the brain looks empty until the person decides, and nothing may get lost until then.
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
    let mut before = remote.names("");
    before.retain(|name| !name.starts_with("packs/"));
    let held_before = held(&remote, &a);

    thief.write(Action::DeviceRemove {
        device: a.opened.store.me().clone(),
        last: Heads::new(),
    });
    let late = thief.opened.store.signed_after(thief.opened.store.me(), 1);
    let planted = thief.plant(&remote, late.to_vec(), vec![]);
    let mut new = Computer::restored(&remote, &kit, "New").unwrap();
    sync_all(&remote, &mut [&mut a, &mut new, &mut thief]);
    for computer in [&a, &new] {
        assert_eq!(computer.texts(), set(&[]));
        assert_eq!(computer.contested(), ["A", "Thief"]);
    }
    // The first one does not get the key with which it could read about the new one.
    assert_eq!((a.names(), new.names()), (vec![], vec!["New".into()]));
    let names = remote.names("");
    assert!(before.iter().all(|name| names.contains(name)));
    assert!(held_before.is_subset(&held(&remote, &new)));

    let (honest, stolen) = (a.opened.store.me(), thief.opened.store.me().clone());
    let last = new.opened.store.heads_for_removal(&stolen, honest);
    let remove = Action::DeviceRemove {
        device: stolen,
        last,
    };
    new.opened.store.write(|w| w.add_as(&kit, remove)).unwrap();
    // The computer that was lost with everything on it is not needed for that.
    remote.files.lock().unwrap().remove(&planted);
    sync_all(&remote, &mut [&mut new]);
    let again = Computer::restored(&remote, &kit, "Again").unwrap();
    for computer in [&new, &again] {
        assert_eq!(computer.texts(), set(&["precious", "harmless"]));
    }
    assert_eq!(again.names(), ["A", "Again", "New"]);
}

/// The same with a recovery kit that was replaced because somebody could have seen it. That person
/// removes the computer that replaced it. Then neither of the two kits lets anybody in, and a
/// computer that nobody has shut out can put an end to it.
#[test]
fn a_replaced_kit_does_not_win_by_removing_the_computer_that_replaced_it() {
    let (mut a, old) = Computer::first("A");
    let remote = Memory::default();
    a.sync(&remote);
    let mut offline = a.invite(&remote, "Offline");
    let remove = Action::DeviceRemove {
        device: a.opened.store.me().clone(),
        last: a.last(&a),
    };
    let op = Op {
        dev: old.public().kit_id(),
        ..a.first_change(&old, remove)
    };
    let new = SecretKey::generate();
    setup::replace_kit(&mut a.opened.store, &a.opened.ring, &new).unwrap();
    a.save("written after that");
    a.sync(&remote);
    a.plant(&remote, vec![a.sign(&old, &op)], vec![]);
    sync_all(&remote, &mut [&mut offline, &mut a]);
    for computer in [&offline, &a] {
        assert_eq!(computer.names(), ["Offline"]);
        assert_eq!(computer.contested(), ["A"]);
        assert!(!computer.belongs(&old) && !computer.belongs(&new));
    }
    for kit in [&old, &new] {
        let result = Computer::restored(&remote, kit, "New").map(|_| ());
        assert!(matches!(result, Err(SetupError::WrongKit)), "{result:?}");
    }

    // The person says that what was done with the old kit does not count, and makes one more.
    let last = SecretKey::generate();
    let kits = [&old, &new].map(|kit| (kit.public().kit_id(), Heads::new()));
    offline.write(Action::RecoverySet {
        key: last.public(),
        proof: recovery_proof(offline.opened.store.vault(), &last),
        old: BTreeMap::from(kits),
    });
    sync_all(&remote, &mut [&mut offline, &mut a]);
    let restored = Computer::restored(&remote, &last, "New").unwrap();
    assert_eq!(restored.names(), ["A", "New", "Offline"]);
    for computer in [&offline, &a, &restored] {
        assert_eq!(computer.texts(), set(&["written after that"]));
        assert!(!computer.belongs(&old) && !computer.belongs(&new));
    }
}

/// A computer that was removed signs its own first change once more, with another content. The
/// removal says that the real one counts, which was harmless.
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
    let change = thief.first_change(&stranger, Action::Unknown);
    // Nobody signed this one. Perhaps the key in it is used.
    let hint = Op {
        seq: 1_000_000,
        prev: Heads::from([OpId::of(b"nothing")]),
        ..thief.first_change(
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
        ..stolen.first_change(key, action)
    };
    stolen.plant(&remote, vec![stolen.sign(key, &op)], vec![]);
    let first = catch_unwind(AssertUnwindSafe(|| a.try_sync(&remote).is_ok()));
    a.remove(&stolen);
    let later = catch_unwind(AssertUnwindSafe(|| a.try_sync(&remote).is_ok()));
    assert_eq!((first.ok(), later.ok()), (Some(true), Some(true)));
}

/// One signed removal that names a change that nobody will ever have.
#[test]
fn a_removal_that_can_never_be_used_does_not_stop_recovery() {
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
    let change = stolen.first_change(&ghost, Action::Unknown);
    let change = stolen.sign(&ghost, &change);
    let removal = stolen.next_change(Action::DeviceRemove {
        device: ghost.public().id(),
        last: Heads::from([OpId::of(b"nobody has this one")]),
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

/// A stolen computer adds a second one and "removes" it, but names a change that never comes. Nobody
/// can use such a removal, so the person sees the second one and can remove it.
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
        last: Heads::from([OpId::of(b"this one never comes")]),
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
    let change = stolen.sign(&ghost, &stolen.first_change(&ghost, action));
    stolen.plant(&remote, vec![change], vec![blob]);
    a.sync(&remote);
    assert_eq!(a.texts(), BTreeSet::new());
}

/// Before anybody notices the theft, the stolen computer makes a new recovery kit. So the person
/// has to say since when it was stolen.
#[test]
fn a_kit_that_a_stolen_computer_made_ends_with_the_computer() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.opened.store.set_clock(|| 500);
    a.sync(&remote);
    let mut stolen = a.invite(&remote, "Stolen");
    stolen.opened.store.set_clock(|| 1_000);
    stolen.save("from before");
    stolen.opened.store.set_clock(|| 2_000);
    let own = SecretKey::generate();
    setup::replace_kit(&mut stolen.opened.store, &stolen.opened.ring, &own).unwrap();
    stolen.sync(&remote);
    a.sync(&remote);
    assert!(a.belongs(&own) && !a.belongs(&kit));

    let device = stolen.opened.store.me().clone();
    let last = a.opened.store.heads_until(&device, 1_500);
    let deeds = a.opened.store.deeds(&device, &last);
    assert_eq!(deeds.members.len(), 1);
    assert_eq!(deeds.members[0].what, What::NewKit(own.public().kit_id()));
    a.write(Action::DeviceRemove { device, last });
    a.sync(&remote);
    a.save("written after the removal");
    a.sync(&remote);
    assert!(!a.belongs(&own) && a.belongs(&kit));

    let result = Computer::restored(&remote, &own, "Thief").map(|_| ());
    assert!(matches!(result, Err(SetupError::WrongKit)), "{result:?}");
    let restored = Computer::restored(&remote, &kit, "New").unwrap();
    assert_eq!(restored.texts(), a.texts());
    assert_eq!(
        a.texts(),
        set(&["from before", "written after the removal"])
    );
}

/// After its removal, the computer makes a new recovery kit, as if it had not heard of it, and with
/// a clock that is slow. That kit is void, but so is the real one until the person decides. It is
/// enough that they remove the computer once more, and say that it was stolen before it did that.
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
    sync_all(&remote, &mut [&mut offline, &mut a]);
    let id = |kit: &SecretKey| kit.public().kit_id();
    for computer in [&offline, &a] {
        let membership = &computer.opened.store.state().membership;
        assert!(membership.is_contested(&id(&kit)));
        assert!(membership.is_out(&id(&own)));
        assert_eq!(computer.names(), ["A", "Offline"]);
    }
    // The keys of the real one are not thrown away.
    let holder = kit.public().id();
    let keys = remote.names("keys/");
    assert!(keys.iter().any(|name| name.contains(holder.as_str())));

    let device = thief.opened.store.me().clone();
    let last = offline.opened.store.heads_for_removal(&device, &id(&kit));
    offline.write(Action::DeviceRemove { device, last });
    offline.save("written in the end");
    sync_all(&remote, &mut [&mut offline, &mut a]);
    for computer in [&offline, &a] {
        assert!(computer.belongs(&kit) && !computer.belongs(&own));
    }
    let restored = Computer::restored(&remote, &kit, "New").unwrap();
    assert_eq!(restored.names(), ["A", "New", "Offline"]);
    assert_eq!(restored.texts(), a.texts());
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
    let op = stolen.first_change(key, action);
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
