//! Whole computers that share a brain through a storage place that is slow, forgetful or hostile.

mod common;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use common::{Computer, Memory};
use mytopus_core::ids::hex;
use mytopus_core::items::{Draft, Who};
use mytopus_core::keychain::in_file;
use mytopus_core::keys::{PairCode, SecretKey};
use mytopus_core::op::{Action, Kind};
use mytopus_core::pairing::{Invitation, Joining, Step};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{self, SetupError};
use mytopus_core::spaces::PERSONAL;
use mytopus_core::sync::{Place, Report, SyncError, look};
use proptest::prelude::*;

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
    let mut invitation = Invitation::new(&remote, a.opened.store.key().clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let mut joining = Joining::new(invitation.code().clone(), "Strange\n\u{7}computer");
    joining.step(dir.path(), &*keychain, &remote).unwrap();
    let guest = invitation.guest(&remote).unwrap().unwrap();
    assert_eq!(guest.name(), "Strange computer");
    invitation.refusal().unwrap().tell(&remote).unwrap();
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
    setup::remove_computer(&mut a.opened.store, b.opened.store.me()).unwrap();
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
    let membership = &a.opened.store.state().membership;
    let new = a.opened.ring.current(membership).unwrap().id();
    assert!(!old_keys.contains(new));
    assert!(b.opened.ring.get(new).is_none());
    // What it writes is ignored, and it is told so.
    let draft = Draft::new(Kind::Fact, PERSONAL, "", "from the thief");
    assert!(b.opened.store.save(&Who::Person, draft).is_err());
}

/// Both computers are lost. The person gets everything back with the recovery kit, and removes them
/// with it. They must hear about it although nobody gives them the new key.
#[test]
fn a_computer_that_was_removed_with_the_recovery_kit_is_told() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("before");
    a.sync(&remote);
    let b = a.invite(&remote, "B");
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let opened = setup::recover(dir.path(), &*keychain, &remote, &kit, "New").unwrap();
    let mut new = Computer {
        opened,
        keychain,
        dir,
    };
    let mut lost = [a, b];
    let store = &mut new.opened.store;
    for computer in &lost {
        let device = computer.opened.store.me().clone();
        let last = store.heads_for_removal(&device, &kit.public().kit_id());
        let remove = Action::DeviceRemove { device, last };
        store.write(|w| w.add_as(&kit, remove)).unwrap();
    }
    new.save("after");
    new.sync(&remote);
    for computer in &mut lost {
        assert!(computer.sync(&remote).removed);
        assert!(!computer.texts().contains("after"));
        assert_eq!(computer.opened.ring.keys().count(), 1);
    }
    assert_eq!(new.opened.ring.keys().count(), 2);
    assert_eq!(new.names(), ["New"]);
    let again = tempfile::tempdir().unwrap();
    let keychain = in_file(again.path());
    let opened = setup::recover(again.path(), &*keychain, &remote, &kit, "Again").unwrap();
    assert_eq!(opened.store.views(&Who::Person).len(), 2);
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

/// Somebody copies the files of a computer to another one, and both go on. Nothing gets lost, but
/// both can do everything in the name of the same computer. So the person has to hear of it.
#[test]
fn a_computer_that_exists_twice_is_noticed() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let mut twin = a.copied();
    a.save("from the real one");
    a.sync(&remote);
    twin.save("from the copy");
    let both = BTreeSet::from([a.opened.store.me().clone()]);
    for _ in 0..2 {
        assert_eq!(twin.sync(&remote).forked, both);
        assert_eq!(a.sync(&remote).forked, both);
    }
    let b = a.invite(&remote, "B");
    assert_eq!(b.texts().len(), 3);
    assert_eq!((a.texts(), twin.texts()), (b.texts(), b.texts()));
}

/// Whoever has the copy waits for the changes of the real computer before each of their own. So
/// there is never a branch, and nobody else can see that two computers sign with the same key. But
/// the real one gets changes under its own name that it has not made.
#[test]
fn a_copy_that_takes_turns_with_the_real_computer_is_noticed_there() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let mut copy = a.copied();
    let me = BTreeSet::from([a.opened.store.me().clone()]);
    let nobody = BTreeSet::new();
    for turn in 0..3 {
        copy.save(&format!("copy {turn}"));
        copy.sync(&remote);
        assert_eq!(b.sync(&remote).forked, nobody);
        assert_eq!(a.sync(&remote).forked, me);
        // It is said once.
        assert_eq!(a.sync(&remote).forked, nobody);
        a.save(&format!("real {turn}"));
        assert_eq!(a.sync(&remote).forked, nobody);
        assert_eq!(copy.sync(&remote).forked, me);
    }
    b.sync(&remote);
    assert_eq!(b.texts().len(), 7);
    assert_eq!((a.texts(), copy.texts()), (b.texts(), b.texts()));
}

/// Whoever runs the storage sees to it that the run stops after the changes were read. Or the
/// program does something else first that needs them, and nobody looks at what that says.
#[test]
fn a_copy_is_noticed_even_if_the_first_run_fails() {
    let mut has_failed_late = false;
    for calls in 1.. {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.save("one");
        a.sync(&remote);
        let mut copy = a.copied();
        copy.save("from the copy");
        copy.sync(&remote);
        a.save("from the real one");
        remote.fail_after(calls);
        let result = a.try_sync(&remote);
        remote.fail_after(0);
        let me = BTreeSet::from([a.opened.store.me().clone()]);
        if let Ok(report) = result {
            assert_eq!(report.forked, me);
            break;
        }
        has_failed_late |= a.texts().len() == 3;
        if calls % 2 == 0 {
            // Somebody cleans up in the storage.
            remote.files.lock().unwrap().remove("mytopus.json");
        }
        a.invite(&remote, "B");
        assert_eq!(a.sync(&remote).forked, me, "failed at call {calls}");
        assert_eq!(a.sync(&remote).forked, BTreeSet::new());
    }
    assert!(has_failed_late);
}

/// A computer that was switched off for a long time gets much that is new, but nothing of its own.
/// The same goes for a new one, and for one that was made with the recovery kit.
#[test]
fn a_computer_that_was_only_away_does_not_exist_twice() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let mut away = a.invite(&remote, "Away");
    away.save("two");
    away.sync(&remote);
    for i in 0..45 {
        a.save(&format!("later {i}"));
        a.sync(&remote);
    }
    let mut new = a.invite(&remote, "New");
    let mut restored = Computer::restored(&remote, &kit, "Restored").unwrap();
    // Its own changes are read once more, because the notes about the storage are gone.
    std::fs::remove_file(away.dir.path().join("vault/remote.json")).unwrap();
    for computer in [&mut away, &mut new, &mut restored, &mut a] {
        for _ in 0..2 {
            assert_eq!(computer.sync(&remote).forked, BTreeSet::new());
        }
        assert_eq!(computer.texts().len(), 47);
    }
}

#[test]
fn a_restored_backup_gets_its_own_later_changes_back() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.save("one");
    a.sync(&remote);
    let mut restored = a.copied();
    a.save("two");
    a.sync(&remote);
    let me = BTreeSet::from([a.opened.store.me().clone()]);
    // Nobody can say whether the other one is gone.
    assert_eq!(restored.sync(&remote).forked, me);
    assert_eq!(restored.texts(), a.texts());
    restored.save("three");
    assert_eq!(restored.sync(&remote).forked, BTreeSet::new());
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
