//! Rule 10 with the real `sync`: a thief has a computer that belongs, and fills the brain with it.

use std::collections::{BTreeMap, HashMap};

use mytopus_core::keychain::in_file;
use mytopus_core::keys::{PairCode, SecretKey, VaultKey};
use mytopus_core::op::{Action, Heads, Op, Signed};
use mytopus_core::pack::Pack;
use mytopus_core::pairing::{Invitation, Joining, Step};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{Recovery, SetupError, remove_computer};
use mytopus_core::store::{Store, StoreError};
use mytopus_core::sync::SyncError;
use mytopus_core::take_over::take_over;

use super::common::{Computer, Memory};

/// Changes in one row that the program of the thief would never sign.
fn row(thief: &Store, actions: impl IntoIterator<Item = Action>) -> Vec<Signed> {
    let me = thief.me();
    let own = thief.entries().filter(|entry| entry.op.dev == *me);
    let number = own.map(|entry| entry.op.seq).max().unwrap_or(0);
    let mut prev = thief.heads_until(me, i64::MAX);
    let others = thief.entries().map(|entry| &entry.op.dev);
    let others = others.filter(|id| *id != me);
    let ends = others.map(|id| (id.clone(), thief.heads_until(id, i64::MAX)));
    let seen: BTreeMap<_, Heads> = ends.collect();
    let mut row = Vec::new();
    for (action, seq) in actions.into_iter().zip(number + 1..) {
        let op = Op {
            v: 1,
            dev: me.clone(),
            seq,
            prev: std::mem::take(&mut prev),
            seen: seen.clone(),
            at: thief.now(),
            action,
        };
        let signed = Signed::new(thief.vault(), thief.key(), &op);
        prev = [signed.id()].into();
        row.push(signed);
    }
    row
}

/// So many of them that there is room for only a few more. They shut out nobody, so they are no
/// reason for a new vault key either.
fn flood(thief: &Store, room: usize) -> Vec<Signed> {
    let used = thief.entries().map(|entry| &entry.op.action);
    let used = used.filter(|action| action.is_membership()).count();
    let nonsense = Action::DeviceRemove {
        device: SecretKey::generate().public().id(),
        last: Heads::new(),
    };
    row(thief, vec![nonsense; 2000 - used - room])
}

/// Put them into the storage as any other pack.
fn send(remote: &Memory, thief: &Computer, ops: Vec<Signed>) {
    let store = &thief.opened.store;
    let key = thief.opened.ring.current(&store.state().membership);
    let pack = Pack {
        ops,
        blobs: HashMap::new(),
    };
    let data = pack.seal(store.vault(), key.expect("X belongs")).unwrap();
    let name = format!("packs/{:032x}.age", remote.names("").len());
    remote.put_new(&name, &data).unwrap();
}

/// The announcements that somebody has signed.
fn announced(store: &Store, by: &Store) -> usize {
    let own = store.entries().filter(|entry| entry.op.dev == *by.me());
    own.filter(|entry| matches!(entry.op.action, Action::Epoch { .. }))
        .count()
}

fn is_too_much<T>(result: Result<T, SyncError>) -> bool {
    matches!(result, Err(SyncError::Store(StoreError::TooMuch)))
}

/// A, H and X belong. X was stolen.
fn after_a_theft() -> (Memory, SecretKey, [Computer; 3]) {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let mut h = a.invite(&remote, "H");
    let mut x = a.invite(&remote, "X");
    for computer in [&mut a, &mut h, &mut x] {
        computer.sync(&remote);
    }
    (remote, kit, [a, h, x])
}

/// "A device takes in nothing of what would go beyond that. It stops, says so, sends nothing and
/// gives nobody a key."
#[test]
fn beyond_the_limits_nobody_sends_anything_or_gets_a_key() {
    let (remote, kit, [mut a, mut h, x]) = after_a_theft();
    let friend = Action::DeviceAdd {
        key: SecretKey::generate().public(),
        name: "F".to_owned(),
    };
    send(&remote, &x, row(&x.opened.store, vec![friend; 11]));
    // Both have something to send, and A has a reason to make a new key.
    h.save("a text");
    let gone = h.opened.store.me().clone();
    remove_computer(&mut a.opened.store, &gone).unwrap();

    let before = remote.files.lock().unwrap().clone();
    for computer in [&mut a, &mut h] {
        assert!(is_too_much(computer.try_sync(&remote)));
        assert_eq!(*remote.files.lock().unwrap(), before);
    }
    let dir = tempfile::tempdir().unwrap();
    let result = Recovery::open(dir.path(), &*in_file(dir.path()), &remote, &kit);
    let is_right = |error| match error {
        SetupError::Store(StoreError::TooMuch) => true,
        SetupError::Sync(error) => is_too_much::<()>(Err(error)),
        _ => false,
    };
    assert!(result.err().is_some_and(is_right));
    assert_eq!(*remote.files.lock().unwrap(), before);

    // Nobody can be added either.
    let mut invitation = Invitation::new(&remote, a.opened.store.key().clone()).unwrap();
    let code = PairCode::from_text(&invitation.code().show()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let mut joining = Joining::new(code, "N");
    let mut step = || joining.step(dir.path(), &*keychain, &remote).unwrap();
    assert!(invitation.guest(&remote).unwrap().is_none());
    assert!(matches!(step(), Step::Waiting));
    let number = invitation.guest(&remote).unwrap().unwrap().number();
    assert!(matches!(step(), Step::Compare));
    assert!(joining.say_yes(&number));
    let opened = &mut a.opened;
    let result = invitation.accept(&mut opened.store, &mut opened.ring, &remote);
    assert!(result.is_err_and(is_right));
    assert_eq!(remote.names("keys/"), {
        let names = before.keys().filter(|name| name.starts_with("keys/"));
        names.cloned().collect::<Vec<_>>()
    });
    assert!(!Store::exists(dir.path()));
}

/// "Only the five newest announcements that count can pass." So X, which belongs, announces five keys
/// that nobody gets, again and again. The others need a new key each time, but only one, and they
/// always have it in common.
#[test]
fn announcements_of_a_thief_cost_one_new_key_each_time() {
    let (remote, _, [mut a, mut h, mut x]) = after_a_theft();
    for round in 1..5 {
        x.sync(&remote);
        let nonsense = (0..5).map(|_| Action::Epoch {
            key: VaultKey::generate().id().clone(),
            proof: String::new(),
        });
        send(&remote, &x, row(&x.opened.store, nonsense));
        for (computer, name) in [(&mut a, "A"), (&mut h, "H")] {
            computer.save(&format!("{round} by {name}"));
            assert!(!computer.sync(&remote).no_key);
        }
        a.sync(&remote);
        assert_eq!(a.texts().len(), 2 * round);
        assert_eq!(a.texts(), h.texts());
        let key = |computer: &Computer| {
            let membership = &computer.opened.store.state().membership;
            let key = computer.opened.ring.current(membership);
            key.expect("there is always one").id().clone()
        };
        assert_eq!(key(&a), key(&h));
        let store = &a.opened.store;
        let new = announced(store, store) + announced(store, &h.opened.store);
        assert_eq!(new, round);
    }
}

/// "A thief can also use up everything at once." It goes from almost nothing to 100 percent with a
/// single file. Then nobody can remove X any more, not even with the kit, and nobody can restore the
/// brain on a new computer. But "because nobody sends anything any more, the thief gets nothing".
#[test]
fn a_thief_who_fills_the_brain_gets_nothing_more() {
    let (remote, kit, [mut a, mut h, mut x]) = after_a_theft();
    send(&remote, &x, flood(&x.opened.store, 0));
    // Every computer was added once, and ten times is the limit.
    assert_eq!(a.opened.store.used(), 10);
    a.save("a secret from after the theft");

    let before = remote.files.lock().unwrap().clone();
    for computer in [&mut a, &mut h, &mut x] {
        for _ in 0..2 {
            assert!(is_too_much(computer.try_sync(&remote)));
            assert!(computer.opened.store.is_full());
        }
    }
    assert_eq!(*remote.files.lock().unwrap(), before);
    assert!(!x.texts().contains("a secret from after the theft"));

    let store = &mut a.opened.store;
    assert_eq!(store.used(), 100);
    let thief = x.opened.store.me().clone();
    let result = remove_computer(store, &thief);
    assert!(matches!(result, Err(StoreError::TooMuch)), "{result:?}");
    let removal = Action::DeviceRemove {
        device: thief,
        last: Heads::new(),
    };
    let result = store.write(|w| w.add_as(&kit, removal).map(drop));
    assert!(matches!(result, Err(StoreError::TooMuch)), "{result:?}");
    assert!(Computer::restored(&remote, &kit, "R").is_err());

    // "Then only a new brain helps."
    let (mut new, _) = Computer::first("A");
    take_over(&a.opened, &mut new.opened, &Default::default()).unwrap();
    assert!(!new.opened.store.is_full());
    assert_eq!(new.texts(), a.texts());
}

/// A device in a full brain "still tells the others about removals". The thief has left room for one
/// more, and the person uses it to shut out X. There is no room for a new vault key, so nothing else
/// is sent. The second time, X is out already and only gets an earlier end, so nobody needs a new key.
#[test]
fn the_last_change_can_be_a_removal() {
    for is_out_already in [false, true] {
        let (remote, _, [mut a, mut h, mut x]) = after_a_theft();
        let thief = x.opened.store.me().clone();
        // The first removal and the new key need two places.
        let room = if is_out_already { 3 } else { 1 };
        send(&remote, &x, flood(&x.opened.store, room));
        a.sync(&remote);
        if is_out_already {
            remove_computer(&mut a.opened.store, &thief).unwrap();
            a.sync(&remote);
        }
        assert!(!a.opened.store.is_full());
        let removal = Action::DeviceRemove {
            device: thief.clone(),
            last: Heads::new(),
        };
        let store = &mut a.opened.store;
        store.write(|w| w.add(removal).map(drop)).unwrap();
        assert!(store.is_full());
        a.save("a secret from after the theft");

        assert!(is_too_much(a.try_sync(&remote)));
        assert!(is_too_much(h.try_sync(&remote)));
        assert!(x.sync(&remote).removed);
        let removals = |computer: &Computer| {
            let membership = &computer.opened.store.state().membership;
            membership.members[&thief].out.len()
        };
        let all = 1 + usize::from(is_out_already);
        // X has heard of the first one, and can read nothing that comes later.
        assert_eq!([&a, &h, &x].map(removals), [all, all, 1]);
        for computer in [&h, &x] {
            assert!(!computer.texts().contains("a secret from after the theft"));
        }
    }
}
