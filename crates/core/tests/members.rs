//! What the program signs about computers and kits, and what it does with what others have signed.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use common::{Computer, Memory};
use mytopus_core::body::Author;
use mytopus_core::folder;
use mytopus_core::ids::{ChatId, DeviceId, Digest, ItemId};
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Action, FORMAT, Heads, Kind, Op, Signed, recovery_proof};
use mytopus_core::setup::{self, SetupError};
use mytopus_core::store::{Incoming, Store, StoreError};

/// The next change in the log of the kit, written by hand.
fn by_kit(store: &Store, kit: &SecretKey, action: Action) -> Signed {
    let id = kit.public().kit_id();
    let mut seen = store.heads();
    let prev = seen.remove(&id).unwrap_or_default();
    let op = Op {
        v: FORMAT,
        dev: id.clone(),
        seq: store.heights().get(&id).unwrap_or(&0) + 1,
        prev,
        seen,
        at: store.now(),
        action,
    };
    Signed::new(store.vault(), kit, &op)
}

/// A newer Mytopus may know actions for kits that this one does not know. Both have to take in the
/// same changes, or everything that comes after such a change would be missing in one of them for
/// good. So every change of a kit is taken in. But only three of them do something.
#[test]
fn a_kit_can_sign_anything_but_most_of_it_does_nothing() {
    let (mut desk, kit) = Computer::first("Desk");
    let item = desk.save("one");
    let store = &mut desk.opened.store;
    let first = store.entries().next().unwrap().id.clone();
    let key = VaultKey::generate();
    let proof = key.proof(&kit.public().kit_id());
    let before = store.state().membership.epochs.clone();
    let actions = [
        Action::Unknown,
        Action::Put {
            item: item.clone(),
            kind: Kind::Fact,
            parents: vec![first.clone()],
            body: Digest::of(&[1; 32], b"something else"),
            ok: true,
            hold: false,
        },
        Action::Delete {
            item: item.clone(),
            kind: Kind::Fact,
            parents: vec![first.clone()],
            by: Author::person(),
        },
        Action::Forget {
            item: item.clone(),
            blobs: BTreeSet::new(),
        },
        Action::ForgetChat {
            chat: ChatId::from_bytes(&[7; 32]),
        },
        Action::Reject {
            item: ItemId::random(),
            op: first,
        },
        Action::Epoch {
            key: key.id().clone(),
            proof,
        },
    ];
    for action in actions {
        let signed = by_kit(store, &kit, action);
        let ops = vec![signed.clone()];
        let blobs = HashMap::new();
        let ingested = store.ingest(Incoming { ops, blobs }).unwrap();
        assert_eq!((ingested.added, ingested.refused), (1, 0), "{}", signed.op);
        assert!(!ingested.newer);
        let state = store.state();
        assert!(!state.membership.counts(&signed.id()), "{}", signed.op);
        assert_eq!(state.membership.epochs, before);
        assert!(!state.newer && state.forgotten_chats.is_empty() && state.disputed.is_empty());
    }
    // What the program signs with the kit comes after all of that, and counts.
    let phone = SecretKey::generate().public();
    let add = Action::DeviceAdd {
        key: phone.clone(),
        name: "Phone".into(),
    };
    store.write(|w| w.add_as(&kit, add).map(drop)).unwrap();
    assert!(store.state().membership.belongs(&phone.id()));
    let result = store.write(|w| w.add_as(&kit, Action::Unknown).map(drop));
    assert!(matches!(result, Err(StoreError::WrongKey)), "{result:?}");
    assert_eq!(desk.texts(), BTreeSet::from(["one".into()]));

    // The same after a start of the program.
    let again = desk.copied();
    assert_eq!(again.names(), ["Desk", "Phone"]);
    assert_eq!(again.texts(), desk.texts());
}

/// The kit K0 has added a computer, and H has added it once more. Then the desk makes the kit K1 in
/// place of K0 and removes H. Whoever looks at the brain as if H had never done anything sees only
/// one reason why that computer is out: the new kit. What H had added does not exist there.
#[test]
fn a_view_gives_no_reason_that_does_not_exist_in_it() {
    let (mut desk, k0) = Computer::first("Desk");
    let store = &mut desk.opened.store;
    let (h, phone) = (SecretKey::generate(), SecretKey::generate().public());
    let add = |key: &SecretKey| Action::DeviceAdd {
        key: key.public(),
        name: "H".into(),
    };
    let add_phone = || Action::DeviceAdd {
        key: phone.clone(),
        name: "Phone".into(),
    };
    store
        .write(|w| {
            w.add_as(&k0, add_phone())?;
            w.add(add(&h))
        })
        .unwrap();
    let h_id = h.public().id();
    let op = Op {
        v: FORMAT,
        dev: h_id.clone(),
        seq: 1,
        prev: Heads::new(),
        seen: store.heads(),
        at: store.now(),
        action: add_phone(),
    };
    let ops = vec![Signed::new(store.vault(), &h, &op)];
    let blobs = HashMap::new();
    let ingested = store.ingest(Incoming { ops, blobs }).unwrap();
    assert_eq!((ingested.added, ingested.refused), (1, 0));

    let k1 = SecretKey::generate();
    let new_kit = Action::RecoverySet {
        key: k1.public(),
        proof: recovery_proof(store.vault(), &k1),
        old: BTreeMap::from([(k0.public().kit_id(), Heads::new())]),
    };
    let removal = Action::DeviceRemove {
        device: h_id.clone(),
        last: Heads::new(),
    };
    let new_kit = store.write(|w| {
        let id = w.add(new_kit)?;
        w.add(removal).map(|_| id)
    });
    let new_kit = new_kit.unwrap();
    let reasons = |store: &Store| {
        let out = &store.state().membership.members[&phone.id()].out;
        let changes: BTreeSet<_> = out.iter().map(|out| out.by.change.clone()).collect();
        assert_eq!(changes.len(), out.len());
        changes
    };
    assert_eq!(reasons(store).len(), 2);
    store.read_as(
        &k1.public().kit_id(),
        BTreeMap::from([(h_id, Heads::new())]),
    );
    assert_eq!(reasons(store), BTreeSet::from([Some(new_kit)]));
}

/// A new kit shuts out all others that are known. One that is only contested could be valid again
/// after the next decision, and nobody would think of it.
#[test]
fn a_new_kit_names_every_other_one() {
    let remote = Memory::default();
    let (mut desk, k0) = Computer::first("Desk");
    desk.sync(&remote);
    let mut laptop = desk.invite(&remote, "Laptop");
    let mut stolen = desk.invite(&remote, "Stolen");
    let new_kit = |computer: &mut Computer| {
        let kit = SecretKey::generate();
        let opened = &mut computer.opened;
        let result = setup::replace_kit(&mut opened.store, &opened.ring, &kit);
        result.map(|()| kit)
    };
    let k1 = new_kit(&mut desk).unwrap();
    for computer in [&mut desk, &mut laptop, &mut stolen] {
        computer.sync(&remote);
    }
    let k2 = new_kit(&mut stolen).unwrap();
    setup::remove_computer(&mut stolen.opened.store, desk.opened.store.me()).unwrap();
    setup::remove_computer(&mut desk.opened.store, stolen.opened.store.me()).unwrap();
    for computer in [&mut stolen, &mut desk, &mut laptop] {
        computer.sync(&remote);
    }
    let id = |kit: &SecretKey| kit.public().kit_id();
    let membership = &laptop.opened.store.state().membership;
    assert!(membership.is_out(&id(&k0)) && !membership.is_contested(&id(&k0)));
    assert!(membership.is_contested(&id(&k1)) && membership.is_contested(&id(&k2)));

    // Nobody who is shut out can make one.
    let result = new_kit(&mut desk);
    let is_refused = matches!(result, Err(SetupError::Store(StoreError::Removed)));
    assert!(is_refused, "{result:?}");
    let k3 = new_kit(&mut laptop).unwrap();
    let store = &laptop.opened.store;
    let mut changes = store.entries().filter(|e| e.op.dev == *store.me());
    let old = changes.find_map(|e| match &e.op.action {
        Action::RecoverySet { old, .. } => Some(old),
        _ => None,
    });
    let old: BTreeMap<_, Heads> = old.expect("the laptop has signed it itself").clone();
    let named: BTreeSet<_> = old.into_keys().collect();
    assert_eq!(named, BTreeSet::from([id(&k0), id(&k1), id(&k2)]));
    let valid: Vec<_> = store.state().membership.valid_kits().collect();
    assert_eq!(valid.len(), 1);
    assert_eq!(valid[0].0, &id(&k3));
}

/// Beyond the limits, nothing is signed or taken in, and everything that is there stays usable. The
/// person hears long before that how much is used.
#[test]
fn nothing_is_written_beyond_the_limits() {
    let (mut desk, kit) = Computer::first("Desk");
    desk.save("one");
    let store = &mut desk.opened.store;
    let phone = SecretKey::generate().public();
    let add = || Action::DeviceAdd {
        key: phone.clone(),
        name: "Phone".into(),
    };
    for count in 1..=10 {
        store.write(|w| w.add(add()).map(drop)).unwrap();
        assert_eq!(store.used(), count * 10);
    }
    let entries = store.entries().count();
    let result = store.write(|w| w.add(add()).map(drop));
    assert!(matches!(result, Err(StoreError::TooMuch)), "{result:?}");
    let ops = vec![by_kit(store, &kit, add())];
    let blobs = HashMap::new();
    let result = store.ingest(Incoming { ops, blobs });
    assert!(matches!(result, Err(StoreError::TooMuch)));
    assert_eq!((store.entries().count(), store.used()), (entries, 100));
    desk.save("two");
    let both = BTreeSet::from(["one".into(), "two".into()]);
    assert_eq!(desk.copied().texts(), both);
}

/// Every computer goes through all changes about members again and again. So they have a limit of
/// their own, or a thief could make them as large as everything else.
#[test]
fn changes_about_members_cannot_be_huge() {
    let (mut desk, _) = Computer::first("Desk");
    let store = &mut desk.opened.store;
    let vault = store.vault().clone();
    // Almost a megabyte: a kit that takes the place of thousands of others that nobody knows.
    let others = (0..27_000_u32).map(|number| DeviceId::of_kit(&number.to_le_bytes()));
    let old: BTreeMap<_, _> = others.map(|id| (id, Heads::new())).collect();
    let new_kit = || {
        let kit = SecretKey::generate();
        Action::RecoverySet {
            key: kit.public(),
            proof: recovery_proof(&vault, &kit),
            old: old.clone(),
        }
    };
    let result = store.write(|w| (0..16).try_for_each(|_| w.add(new_kit()).map(drop)));
    result.unwrap();
    let used = store.used();
    assert!((95..=100).contains(&used), "{used} percent");
    let result = store.write(|w| w.add(new_kit()).map(drop));
    assert!(matches!(result, Err(StoreError::TooMuch)), "{result:?}");
    desk.save("one");
    assert_eq!(desk.copied().texts(), BTreeSet::from(["one".into()]));
}

/// It takes a while to find out whether a vault key is clean, and a stolen computer could announce
/// thousands. So only the five newest announcements are examined. Whoever belongs still gets to a
/// clean key, because a new one is always the newest.
#[test]
fn only_the_newest_vault_keys_are_clean() {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut phone = desk.invite(&remote, "Phone");
    let clean = |computer: &Computer| {
        let epochs = &computer.opened.store.state().membership.epochs;
        let clean = epochs.iter().map(|epoch| epoch.is_clean);
        clean.collect::<Vec<_>>()
    };
    let current = |computer: &Computer| {
        let membership = &computer.opened.store.state().membership;
        let key = computer.opened.ring.current(membership);
        key.map(|key| key.id().clone())
    };
    let first = current(&phone);
    assert!(first.is_some() && first == current(&desk));

    // The phone is stolen, and announces keys that nobody ever gets.
    let thief = phone.opened.store.me().clone();
    for _ in 0..20 {
        let key = VaultKey::generate();
        let (key, proof) = (key.id().clone(), key.proof(&thief));
        let store = &mut phone.opened.store;
        let result = store.write(|w| w.add(Action::Epoch { key, proof }).map(drop));
        result.unwrap();
    }
    assert_eq!(clean(&phone), [vec![false; 16], vec![true; 5]].concat());
    assert_eq!(current(&phone), None);
    phone.sync(&remote);
    let second = current(&phone);
    assert!(second.is_some() && second != first);
    desk.sync(&remote);
    assert_eq!(current(&desk), second);

    setup::remove_computer(&mut desk.opened.store, &thief).unwrap();
    assert_eq!(current(&desk), None);
    desk.sync(&remote);
    let third = current(&desk);
    assert!(third.is_some() && third != first && third != second);
    assert_eq!(clean(&desk), [vec![false; 22], vec![true]].concat());
    desk.save("one");
    let laptop = desk.invite(&remote, "Laptop");
    assert_eq!(current(&laptop), third);
    assert_eq!(laptop.texts(), BTreeSet::from(["one".into()]));
}

/// A stolen computer says that nothing counts of what the laptop has ever done. Then the entries of
/// the laptop are gone for the others, and so are their files in the readable folder. That must not
/// look as if the person had deleted them, because they come back when the thief is out. What the
/// person wrote into one of these files in the meantime stays as something new.
#[test]
fn what_a_thief_has_voided_comes_back_with_its_file() {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut laptop = desk.invite(&remote, "Laptop");
    let mut stolen = desk.invite(&remote, "Stolen");
    for text in ["one", "two"] {
        laptop.save(text);
    }
    for computer in [&mut laptop, &mut desk, &mut stolen] {
        computer.sync(&remote);
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("Mytopus");
    let file = |name: &str| dir.join(format!("personal/facts/{name}.md"));
    let look = |computer: &mut Computer| {
        let report = folder::sync(&mut computer.opened.store, &dir).unwrap();
        assert_eq!(report.problems, []);
        report.taken
    };
    assert_eq!(look(&mut desk), 0);
    assert!(file("one").is_file() && file("two").is_file());

    let nothing_counts_of = |device: &DeviceId| Action::DeviceRemove {
        device: device.clone(),
        last: Heads::new(),
    };
    let honest = laptop.opened.store.me().clone();
    let store = &mut stolen.opened.store;
    let result = store.write(|w| w.add(nothing_counts_of(&honest)).map(drop));
    result.unwrap();
    stolen.sync(&remote);
    desk.sync(&remote);
    assert_eq!(desk.texts(), BTreeSet::new());
    // The person writes into one of the files before Mytopus has looked at the folder again.
    let text = std::fs::read_to_string(file("two")).unwrap();
    std::fs::write(file("two"), text.replace("two\n", "two, and more\n")).unwrap();
    assert_eq!(look(&mut desk), 1);
    assert!(!file("one").exists());
    let written = "two, and more".to_owned();
    assert_eq!(desk.texts(), BTreeSet::from([written.clone()]));

    let store = &mut desk.opened.store;
    let removal = nothing_counts_of(stolen.opened.store.me());
    let all = store.removals(store.me(), removal, &BTreeSet::from([honest.clone()]));
    let result = store.write(|w| all.into_iter().try_for_each(|a| w.add(a).map(drop)));
    result.unwrap();
    assert!(store.state().membership.belongs(&honest));
    for _ in 0..2 {
        assert_eq!(look(&mut desk), 0);
        assert!(file("one").is_file());
        let all = BTreeSet::from(["one".into(), "two".into(), written.clone()]);
        assert_eq!(desk.texts(), all);
    }
}
