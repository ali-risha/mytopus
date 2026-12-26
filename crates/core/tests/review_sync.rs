//! Files that are wrong, damaged or lost, in the storage or on a computer.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use common::{Computer, Memory};
use flate2::Compression;
use flate2::write::GzEncoder;
use mytopus_core::blobs::Blob;
use mytopus_core::ids::random_bytes;
use mytopus_core::items::{Draft, Who};
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Action, Kind, Op, Signed};
use mytopus_core::pack::Pack;
use mytopus_core::remote::{Remote, RemoteError, RemoteFile};
use mytopus_core::setup::{self, Opened, SetupError};
use mytopus_core::spaces::PERSONAL;
use mytopus_core::store::now_ms;
use mytopus_core::sync::{Report, SyncError, sync};

/// A brain with one text, whose storage a removed computer can still write to.
fn brain_and_thief(remote: &Memory) -> (Computer, SecretKey, Computer) {
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(remote);
    let thief = a.invite(remote, "Thief");
    setup::remove_computer(&mut a.opened.store, thief.opened.store.me()).unwrap();
    a.sync(remote);
    (a, kit, thief)
}

/// Put changes into the storage that are encrypted with the first vault key.
fn plant(remote: &Memory, thief: &Computer, ops: Vec<Signed>) {
    let store = &thief.opened.store;
    let key = thief.opened.ring.get(&store.genesis().key).unwrap();
    // The largest file is read last, so there is something in it that nobody needs.
    let filler = Blob::new(random_bytes::<9000>().to_vec());
    let blobs = HashMap::from([(filler.digest(), filler)]);
    let data = Pack { ops, blobs }.seal(store.vault(), key).unwrap();
    let name = format!("packs/{}.age", "f".repeat(32));
    remote.files.lock().unwrap().insert(name, data);
}

/// The texts that somebody gets who has only the recovery kit.
fn restored(remote: &Memory, kit: &SecretKey) -> Result<BTreeSet<String>, SetupError> {
    Computer::restored(remote, kit, "New").map(|computer| computer.texts())
}

/// A storage that has the same files now, and then goes its own way.
fn snapshot(remote: &Memory) -> Memory {
    let copy = Memory::default();
    let files = remote.files.lock().unwrap().clone();
    copy.files.lock().unwrap().extend(files);
    copy
}

/// Everything that is readable in the storage, by name, with the keys of a computer.
fn packs(remote: &Memory, by: &Computer) -> Vec<(String, Pack)> {
    let (store, ring) = (&by.opened.store, &by.opened.ring);
    let files = remote.files.lock().unwrap();
    let packs = files.iter().filter(|(name, _)| name.starts_with("packs/"));
    let opened = packs.filter_map(|(name, data)| {
        let pack = Pack::open(store.vault(), ring.keys(), data).ok()?;
        Some((name.clone(), pack))
    });
    opened.collect()
}

fn seal(pack: &Pack, by: &Computer) -> Vec<u8> {
    let Opened { store, ring } = &by.opened;
    let key = ring.current(&store.state().membership).unwrap();
    pack.seal(store.vault(), key).unwrap()
}

/// Cut a file in the storage to its first half, as after an upload that was interrupted.
fn cut_in_half(remote: &Memory, name: &str) {
    let mut files = remote.files.lock().unwrap();
    let data = files.get_mut(name).unwrap();
    data.truncate(data.len() / 2);
}

/// Change one byte in every file with contents on a computer, and start Mytopus there again.
fn damage_contents(computer: &mut Computer) {
    let mut open = vec![computer.dir.path().join("vault/blobs")];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                damage(&path);
            }
        }
    }
    computer.opened = setup::open(computer.dir.path(), &*computer.keychain).unwrap();
}

fn damage(file: &Path) {
    let mut data = std::fs::read(file).unwrap();
    let middle = data.len() / 2;
    data[middle] ^= 0x80;
    std::fs::write(file, data).unwrap();
}

/// The files in the storage that were not there before.
fn new_packs(remote: &Memory, before: &[String]) -> Vec<String> {
    let mut names = remote.names("packs/");
    names.retain(|name| !before.contains(name));
    names
}

#[test]
fn a_record_without_a_signature_does_not_replace_a_real_one() {
    let remote = Memory::default();
    let (a, kit, thief) = brain_and_thief(&remote);
    let real = a.opened.store.signed_after(a.opened.store.me(), 0)[0].clone();
    let other = Op {
        at: 5,
        ..real.read().unwrap()
    };
    let other = Signed {
        op: serde_json::to_string(&other).unwrap(),
        sig: "00".into(),
    };
    plant(&remote, &thief, vec![other]);
    assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
}

#[test]
fn a_record_without_a_signature_does_not_stop_everything() {
    let remote = Memory::default();
    let (mut a, _, thief) = brain_and_thief(&remote);
    let newer = Signed {
        op: r#"{"v":2}"#.into(),
        sig: "00".into(),
    };
    plant(&remote, &thief, vec![newer]);
    a.save("later");
    assert!(a.try_sync(&remote).is_ok());
}

/// The next change of a computer, in a format that only a newer Mytopus understands.
fn newer_change(by: &Computer) -> Signed {
    let store = &by.opened.store;
    let number = store.heights().get(store.me()).unwrap_or(&0) + 1;
    let op = format!(r#"{{"v":2,"dev":"{}","seq":{number}}}"#, store.me());
    let message = ["mytopus/op/v1", store.vault().as_str(), &op].join("\0");
    let sig = store.key().sign(message.as_bytes());
    Signed { op, sig }
}

/// A storage whose files look so large that each one is read on its own.
struct Large(Memory);

impl Remote for Large {
    fn describe(&self) -> String {
        self.0.describe()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        let mut files = self.0.list(prefix)?;
        for file in &mut files {
            file.size += 20 << 20;
        }
        Ok(files)
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        self.0.get(name, max)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        self.0.put_new(name, data)
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        self.0.delete(name)
    }
}

/// Nobody can go on without the changes of a computer that has a newer Mytopus. A stolen computer
/// can use that to stop the others, but only until they hear that it was removed, whatever they
/// read first.
#[test]
fn a_removed_computer_can_not_demand_an_update() {
    let mut storage = Large(Memory::default());
    let (mut a, _) = Computer::first("A");
    a.sync(&storage.0);
    let mut b = a.invite(&storage.0, "B");
    let thief = a.invite(&storage.0, "Thief");
    let key = &thief.opened.ring;
    let key = key.get(&thief.opened.store.genesis().key).unwrap();
    let pack = Pack {
        ops: vec![newer_change(&thief)],
        ..Pack::default()
    };
    let pack = pack.seal(thief.opened.store.vault(), key).unwrap();
    let first = format!("packs/{}.age", "0".repeat(32));
    storage.0.files.get_mut().unwrap().insert(first, pack);
    let mut try_sync = |storage: &Large| sync(&mut b.opened.store, &mut b.opened.ring, storage);
    for _ in 0..2 {
        assert!(matches!(try_sync(&storage), Err(SyncError::Newer)));
    }
    a.save("later");
    setup::remove_computer(&mut a.opened.store, thief.opened.store.me()).unwrap();
    a.sync(&storage.0);
    assert!(try_sync(&storage).is_ok());
    assert_eq!(b.texts(), a.texts());
}

/// The same with a pack that has a newer format.
#[test]
fn a_newer_pack_only_counts_with_a_key_that_no_removed_computer_has() {
    let remote = Memory::default();
    let (mut a, _, thief) = brain_and_thief(&remote);
    let newer = |by: &Computer| {
        let Opened { store, ring } = &by.opened;
        let mut zip = GzEncoder::new(Vec::new(), Compression::default());
        writeln!(zip, r#"{{"mytopus":2,"vault":"{}"}}"#, store.vault()).unwrap();
        let key = ring.keys().find(|key| {
            let is_first = *key.id() == store.genesis().key;
            is_first == (store.me() == thief.opened.store.me())
        });
        key.unwrap().seal(&zip.finish().unwrap()).unwrap()
    };
    let (from_thief, from_a) = (newer(&thief), newer(&a));
    let put = |name: &str, data| {
        let name = format!("packs/{}.age", name.repeat(32));
        remote.files.lock().unwrap().insert(name, data);
    };
    put("0", from_thief);
    assert_eq!(a.sync(&remote).unreadable, 1);
    put("1", from_a);
    for _ in 0..2 {
        assert!(matches!(a.try_sync(&remote), Err(SyncError::Newer)));
    }
}

/// Somebody who knows no key at all puts a file into the storage that looks encrypted and names
/// very many receivers. Reading all of them would take hours.
#[test]
fn a_file_with_very_many_receivers_does_not_keep_a_computer_busy() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut file = b"age-encryption.org/v1\n".to_vec();
    file.extend(b"-> x\n\n".repeat(1_000_000));
    let name = format!("packs/{}.age", "0".repeat(32));
    remote.files.lock().unwrap().insert(name, file);
    let start = Instant::now();
    a.sync(&remote);
    let time = start.elapsed();
    assert!(time < Duration::from_secs(20), "{time:?}");
}

/// A server that says that all its files are empty.
struct Liar {
    files: Memory,
    /// The list of files that the program has finished with. It is written after every batch.
    notes: PathBuf,
    /// That list at the last look, the bytes that were fetched since then, and the most ever.
    fetched: Mutex<(Vec<u8>, usize, usize)>,
}

impl Remote for Liar {
    fn describe(&self) -> String {
        self.files.describe()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        let mut files = self.files.list(prefix)?;
        for file in &mut files {
            file.size = 0;
        }
        Ok(files)
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        let data = self.files.get(name, max)?;
        let notes = std::fs::read(&self.notes).unwrap_or_default();
        let mut fetched = self.fetched.lock().unwrap();
        if fetched.0 != notes {
            *fetched = (notes, 0, fetched.2);
        }
        fetched.1 += data.len();
        fetched.2 = fetched.2.max(fetched.1);
        Ok(data)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        self.files.put_new(name, data)
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        self.files.delete(name)
    }
}

/// Files are read in parts of 16 megabytes, so that they fit into the memory. A file may have 72.
#[test]
fn a_server_that_lies_about_sizes_does_not_fill_the_memory() {
    let (mut a, _) = Computer::first("A");
    let liar = Liar {
        files: Memory::default(),
        notes: a.dir.path().join("vault/remote.json"),
        fetched: Mutex::default(),
    };
    a.sync(&liar.files);
    for i in 0..100 {
        let name = format!("packs/{i:032x}.age");
        let data = vec![b'x'; 1 << 20];
        liar.files.files.lock().unwrap().insert(name, data);
    }
    sync(&mut a.opened.store, &mut a.opened.ring, &liar).unwrap();
    let most = liar.fetched.lock().unwrap().2 >> 20;
    assert!(most <= 72 + 16, "{most} megabytes at the same time");
}

#[test]
fn contents_that_are_damaged_here_come_back() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    // Its file is so large that it is not kept together with the texts.
    let mut skill = Draft::new(Kind::Skill, PERSONAL, "skill", "text");
    let content = random_bytes::<50_000>().to_vec();
    skill.files.insert("a.bin".into(), Some(content.clone()));
    let id = a.opened.store.save(&Who::Person, skill).unwrap().id;
    a.sync(&remote);
    let file = |a: &Computer| {
        let view = a.opened.store.view(&Who::Person, &id)?;
        let blob = &view.body.files["a.bin"].blob;
        a.opened.store.blobs().get(blob).unwrap()
    };
    assert_eq!(file(&a).unwrap().data, content);
    damage_contents(&mut a);
    assert!(a.texts().is_empty());
    a.sync(&remote);
    // The text is back. Only now can somebody look at the file, and that is how it is noticed.
    assert!(a.texts().len() == 1 && file(&a).is_none());
    let report = a.sync(&remote);
    assert_eq!(file(&a).unwrap().data, content);
    assert_eq!((report.missing_contents, report.sent), (0, 0));

    // Nobody has them any more. The computer says so, and everything else goes on.
    damage_contents(&mut a);
    assert!(a.texts().is_empty());
    let packs = remote.names("packs/");
    remote
        .files
        .lock()
        .unwrap()
        .retain(|n, _| !packs.contains(n));
    a.save("later");
    for _ in 0..2 {
        assert_eq!(a.sync(&remote).missing_contents, 1);
    }
    let b = a.invite(&remote, "B");
    assert_eq!(b.texts(), BTreeSet::from(["later".into()]));
}

/// One pack has the text and another one the change that belongs to it. They can come in any order.
#[test]
fn contents_that_come_before_their_change_are_not_lost() {
    for contents_first in [true, false] {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.sync(&remote);
        let mut b = a.invite(&remote, "B");
        a.sync(&remote);
        let before = remote.names("packs/");
        a.save("precious");
        a.sync(&remote);
        let [name] = &new_packs(&remote, &before)[..] else {
            panic!("one new pack");
        };
        let data = remote.files.lock().unwrap().remove(name).unwrap();
        let (store, ring) = (&a.opened.store, &a.opened.ring);
        let pack = Pack::open(store.vault(), ring.keys(), &data).unwrap();
        let contents = Pack {
            ops: Vec::new(),
            blobs: pack.blobs,
        };
        let changes = Pack {
            ops: pack.ops,
            blobs: HashMap::new(),
        };
        let mut parts = [(contents, 0), (changes, 1)];
        if !contents_first {
            parts.reverse();
        }
        for (n, (part, missing)) in parts.into_iter().enumerate() {
            let data = part.seal(store.vault(), ring.keys().next().unwrap());
            let name = format!("packs/{n:032x}.age");
            remote.files.lock().unwrap().insert(name, data.unwrap());
            let report = b.sync(&remote);
            let missing = if contents_first { 0 } else { missing };
            assert_eq!(report.missing_contents, missing);
        }
        assert_eq!(b.texts(), a.texts());
    }
}

#[test]
fn a_damaged_pack_is_sent_again() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let before = remote.names("packs/");
    a.save("precious");
    a.sync(&remote);
    let new = new_packs(&remote, &before);
    assert_eq!(new.len(), 1);
    cut_in_half(&remote, &new[0]);
    // The computer that has everything goes on for a long time.
    for i in 0..5 {
        a.save(&format!("later {i}"));
        assert_eq!(a.sync(&remote).unreadable, 0);
    }
    assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
    // What is left of the damaged file is of no use to anybody.
    assert!(!remote.names("packs/").contains(&new[0]));
}

/// Another computer notices the damage as well, and sends what it has.
#[test]
fn a_damaged_pack_of_a_computer_that_is_gone_is_sent_again() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    for name in remote.names("packs/") {
        cut_in_half(&remote, &name);
    }
    b.sync(&remote);
    assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
}

/// A removed computer replaces packs with copies that others can't use. The computer that sent them
/// must not believe that everything is still there.
#[test]
fn copies_that_only_look_right_do_not_count_as_sent() {
    for only_for_a in [true, false] {
        let remote = Memory::default();
        let (mut a, kit, thief) = brain_and_thief(&remote);
        let (store, ring) = (&thief.opened.store, &thief.opened.ring);
        let mut copy = Pack::default();
        let mut files = remote.files.lock().unwrap();
        files.retain(|name, data| {
            let pack = Pack::open(store.vault(), ring.keys(), data);
            let Some(pack) = pack.ok().filter(|_| name.starts_with("packs/")) else {
                return true;
            };
            copy.ops.extend(pack.ops);
            copy.blobs.extend(pack.blobs);
            false
        });
        assert!(!copy.ops.is_empty() && !copy.blobs.is_empty());
        let (known, secret) = (
            ring.get(&store.genesis().key).unwrap(),
            VaultKey::generate(),
        );
        if only_for_a {
            let name = format!("keys/{}-{}.age", secret.id(), a.opened.store.me());
            let wrapped = secret.wrap(&a.opened.store.key().public()).unwrap();
            files.insert(name, wrapped);
        } else {
            for signed in &mut copy.ops {
                signed.sig = "00".repeat(64);
            }
        }
        let key = if only_for_a { &secret } else { known };
        let name = format!("packs/{}.age", "f".repeat(32));
        files.insert(name, copy.seal(store.vault(), key).unwrap());
        drop(files);
        a.sync(&remote);
        assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
    }
}

/// Bring two computers up to date at the same moment: each one looks at the storage before the
/// other one changes it.
fn sync_both(remote: &Memory, a: &mut Computer, b: &mut Computer) {
    let (one, two) = (snapshot(remote), snapshot(remote));
    a.sync(&one);
    b.sync(&two);
    let (one, two) = (one.files.into_inner(), two.files.into_inner());
    let (one, two) = (one.unwrap(), two.unwrap());
    let before = remote.names("");
    let mut files = remote.files.lock().unwrap();
    files.retain(|name, _| one.contains_key(name) && two.contains_key(name));
    files.extend(
        one.into_iter()
            .chain(two)
            .filter(|(name, _)| !before.contains(name)),
    );
}

/// Whether some of the packs that a computer can open have this text.
fn is_there(remote: &Memory, by: &Computer, text: &str) -> bool {
    let packs = packs(remote, by);
    let mut blobs = packs.iter().flat_map(|(_, pack)| pack.blobs.values());
    blobs.any(|blob| String::from_utf8_lossy(&blob.data).contains(text))
}

/// Somebody copies the disk of a computer. Both go on, and erase something and merge small packs.
#[test]
fn a_copied_computer_does_not_take_anything_away() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    let erased = a.save("to be erased");
    for i in 0..30 {
        a.save(&format!("early {i}"));
        a.sync(&remote);
    }
    let mut twin = a.copied();
    a.save("from the real one");
    a.sync(&remote);
    twin.opened.store.forget(&Who::Person, &erased).unwrap();
    for i in 0..15 {
        twin.save(&format!("from the copy {i}"));
        twin.sync(&remote);
    }
    a.sync(&remote);
    assert_eq!(a.texts().len(), 30 + 1 + 15);
    assert_eq!(a.texts(), twin.texts());
    assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
}

/// Everybody hears of a kit that was made on the copy. If the real one makes a kit at the same time,
/// both work.
#[test]
fn a_recovery_kit_from_a_copied_computer_is_as_good_as_any() {
    let remote = Memory::default();
    let (mut a, old) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let mut twin = a.copied();
    let kits = [SecretKey::generate(), SecretKey::generate()];
    for (computer, kit) in [&mut a, &mut twin].into_iter().zip(&kits) {
        let Opened { store, ring } = &mut computer.opened;
        setup::replace_kit(store, ring, kit).unwrap();
    }
    for _ in 0..2 {
        a.sync(&remote);
        twin.sync(&remote);
    }
    for kit in &kits {
        assert_eq!(restored(&remote, kit).unwrap(), a.texts());
    }
    assert!(matches!(restored(&remote, &old), Err(SetupError::WrongKit)));
}

/// Only the text of a new entry is in the storage yet, and another computer replaces the pack that
/// has it.
#[test]
fn contents_that_nobody_knows_yet_are_not_deleted() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    let erased = a.save("to be erased");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let before = remote.names("packs/");
    a.save("precious");
    a.sync(&remote);
    let new = new_packs(&remote, &before);
    let (mut together, mut late) = (Pack::default(), Pack::default());
    for (name, pack) in packs(&remote, &a) {
        let changes = if new.contains(&name) {
            &mut late.ops
        } else {
            &mut together.ops
        };
        changes.extend(pack.ops);
        together.blobs.extend(pack.blobs);
        remote.delete(&name).unwrap();
    }
    let put = |name: &str, pack: &Pack| {
        let name = format!("packs/{}.age", name.repeat(32));
        remote.put_new(&name, &seal(pack, &a)).unwrap();
    };
    put("0", &together);
    b.sync(&remote);
    b.opened.store.forget(&Who::Person, &erased).unwrap();
    b.sync(&remote);
    assert!(!is_there(&remote, &b, "to be erased"));
    put("1", &late);
    b.sync(&remote);
    let expected = BTreeSet::from(["precious".to_owned()]);
    assert_eq!(b.texts(), expected);
    assert_eq!(restored(&remote, &kit).unwrap(), expected);
}

/// Each of them replaces a pack, and finds that something in it is also in the other one.
#[test]
fn two_computers_that_tidy_up_at_the_same_time_leave_everything_there() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    let one = a.save("first to be erased");
    let two = a.save("second to be erased");
    a.save("precious");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    a.sync(&remote);
    let mut all = Pack::default();
    for (name, pack) in packs(&remote, &a) {
        all.ops.extend(pack.ops);
        all.blobs.extend(pack.blobs);
        remote.delete(&name).unwrap();
    }
    for (n, other) in ["second to be", "first to be"].into_iter().enumerate() {
        let mut part = all.clone();
        let is_other = |blob: &Blob| String::from_utf8_lossy(&blob.data).contains(other);
        part.blobs.retain(|_, blob| !is_other(blob));
        let name = format!("packs/{n:032x}.age");
        remote.put_new(&name, &seal(&part, &a)).unwrap();
    }
    sync_both(&remote, &mut a, &mut b);
    a.opened.store.forget(&Who::Person, &one).unwrap();
    b.opened.store.forget(&Who::Person, &two).unwrap();
    sync_both(&remote, &mut a, &mut b);
    assert!(is_there(&remote, &a, "precious"));
    assert!(!is_there(&remote, &a, "to be erased"));
    let expected = BTreeSet::from(["precious".to_owned()]);
    assert_eq!(restored(&remote, &kit).unwrap(), expected);
}

/// The network fails at each point while a computer erases something and merges its small packs.
#[test]
fn a_run_that_stops_while_it_tidies_up_loses_nothing() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    let mut skill = Draft::new(Kind::Skill, PERSONAL, "skill", "to be erased");
    let large = random_bytes::<300_000>().to_vec();
    skill.files.insert("large".into(), Some(large));
    let erased = a.opened.store.save(&Who::Person, skill).unwrap().id;
    a.sync(&remote);
    // With one more, there are enough small packs.
    for i in 1..40 {
        a.save(&format!("text {i}"));
        a.sync(&remote);
        assert_eq!(remote.names("packs/").len(), 1 + i);
    }
    a.opened.store.forget(&Who::Person, &erased).unwrap();
    a.save("last");
    let before = remote.names("packs/");
    // The new pack comes at call 5. After 41 calls that read, the copy of everything comes at 47.
    let mut left = BTreeSet::new();
    for calls in [5, 6, 30, 47, 48, 49, 50, 70, 0] {
        let (remote, mut a) = (snapshot(&remote), a.copied());
        remote.fail_after(calls);
        assert_eq!(a.try_sync(&remote).is_ok(), calls == 0);
        remote.fail_after(0);
        let names = remote.names("packs/");
        left.insert(before.iter().filter(|name| names.contains(name)).count());
        let mut found = restored(&snapshot(&remote), &kit).unwrap();
        found.remove("to be erased");
        let mut expected = a.texts();
        if calls == 5 {
            expected.remove("last");
        }
        assert_eq!(found, expected, "stopped at call {calls}");
        a.sync(&remote);
        assert!(!is_there(&remote, &a, "to be erased"));
        assert!(remote.names("packs/").len() < 5);
        assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
    }
    // It really stopped before the first one was deleted, and in the middle.
    assert!(left.contains(&40) && left.contains(&0), "{left:?}");
    assert!(left.iter().any(|n| (10..30).contains(n)), "{left:?}");
}

/// A storage that keeps every file, for example because somebody protected them against changes.
struct Keeper(Memory);

impl Remote for Keeper {
    fn describe(&self) -> String {
        self.0.describe()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.0.list(prefix)
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        self.0.get(name, max)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        self.0.put_new(name, data)
    }

    fn delete(&self, _: &str) -> Result<(), RemoteError> {
        Err(RemoteError::Denied("files are protected".into()))
    }
}

#[test]
fn a_storage_that_refuses_to_delete_does_not_fill_up() {
    let keeper = Keeper(Memory::default());
    let (mut a, kit) = Computer::first("A");
    let erased = a.save("to be erased");
    let sync = |a: &mut Computer| sync(&mut a.opened.store, &mut a.opened.ring, &keeper);
    sync(&mut a).unwrap();
    a.opened.store.forget(&Who::Person, &erased).unwrap();
    for i in 0..45 {
        a.save(&format!("text {i}"));
        // The person has to know that it could not be erased. New texts arrive all the same.
        assert!(sync(&mut a).is_err());
    }
    let count = keeper.0.names("packs/").len();
    assert!(count < 50, "{count}");
    for _ in 0..3 {
        assert!(sync(&mut a).is_err());
    }
    assert_eq!(keeper.0.names("packs/").len(), count);
    a.sync(&keeper.0);
    assert!(!is_there(&keeper.0, &a, "to be erased"));
    assert!(keeper.0.names("packs/").len() < 10);
    assert_eq!(restored(&keeper.0, &kit).unwrap(), a.texts());
}

/// A storage that is full, but says that it has saved everything.
struct Full(Memory);

impl Remote for Full {
    fn describe(&self) -> String {
        self.0.describe()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.0.list(prefix)
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        self.0.get(name, max)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        self.0.put_new(name, &vec![0; data.len()])
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        self.0.delete(name)
    }
}

#[test]
fn a_pack_is_only_deleted_after_a_look_at_its_copy() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    let erased = a.save("to be erased");
    a.save("precious");
    a.sync(&remote);
    let before = remote.names("packs/");
    a.opened.store.forget(&Who::Person, &erased).unwrap();
    let full = Full(remote);
    for _ in 0..3 {
        sync(&mut a.opened.store, &mut a.opened.ring, &full).unwrap();
    }
    let names = full.0.names("packs/");
    assert!(before.iter().all(|name| names.contains(name)));
    assert!(names.len() < before.len() + 5, "{names:?}");
    a.sync(&full.0);
    assert!(!is_there(&full.0, &a, "to be erased"));
    assert_eq!(restored(&full.0, &kit).unwrap(), a.texts());
}

/// What a removed computer did after its last change that counts does not count, and it must not keep
/// the others busy for ever either.
#[test]
fn an_order_to_erase_that_does_not_count_is_ignored() {
    static LATER: AtomicI64 = AtomicI64::new(0);
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let id = b.save("precious");
    b.sync(&remote);
    let mut thief = a.invite(&remote, "Thief");
    a.sync(&remote);
    let me = thief.opened.store.me().clone();
    let last = thief.opened.store.heads_until(&me, i64::MAX);
    let count = thief.opened.store.heights().get(&me).copied();
    // It only sends the order, so the text is still in the storage.
    thief.opened.store.forget(&Who::Person, &id).unwrap();
    let ops = thief.opened.store.signed_after(&me, count.unwrap_or(0));
    let ops = ops.to_vec();
    let pack = Pack {
        ops,
        blobs: HashMap::new(),
    };
    let name = format!("packs/{}.age", "f".repeat(32));
    remote.put_new(&name, &seal(&pack, &a)).unwrap();
    a.sync(&remote);
    assert!(a.texts().is_empty());
    let remove = Action::DeviceRemove { device: me, last };
    a.opened.store.write(|w| w.add(remove)).unwrap();
    a.opened
        .store
        .set_clock(|| now_ms() + LATER.load(Ordering::SeqCst));
    a.sync(&remote);
    assert_eq!(a.texts(), BTreeSet::from(["precious".to_owned()]));
    LATER.store(25 * 60 * 60 * 1000, Ordering::SeqCst);
    a.sync(&remote);
    let names = remote.names("");
    for _ in 0..2 {
        assert_eq!(a.sync(&remote), Report::default());
    }
    assert_eq!(remote.names(""), names);
    assert_eq!(a.texts(), BTreeSet::from(["precious".to_owned()]));
}

/// One computer erases a skill while another one changes it and adds a file. Neither the new text nor
/// the file may stay in the storage, even if the other computer never comes back.
#[test]
fn a_late_edit_of_an_erased_entry_leaves_nothing() {
    static LATER: AtomicI64 = AtomicI64::new(0);
    for comes_back in [true, false] {
        LATER.store(0, Ordering::SeqCst);
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.save("precious");
        let mut skill = Draft::new(Kind::Skill, PERSONAL, "skill", "first text");
        skill.files.insert("a".into(), Some(b"first file".to_vec()));
        let id = a.opened.store.save(&Who::Person, skill).unwrap().id;
        a.sync(&remote);
        let mut b = a.invite(&remote, "B");
        a.sync(&remote);
        a.opened.store.forget(&Who::Person, &id).unwrap();
        let mut edit = Draft::of(&b.opened.store.view(&Who::Person, &id).unwrap());
        edit.text = "late text".into();
        edit.files.insert("b".into(), Some(b"late file".to_vec()));
        b.opened.store.save(&Who::Person, edit).unwrap();
        sync_both(&remote, &mut a, &mut b);
        assert!(is_there(&remote, &a, "late text") && is_there(&remote, &a, "late file"));
        a.opened
            .store
            .set_clock(|| now_ms() + LATER.load(Ordering::SeqCst));
        a.sync(&remote);
        if comes_back {
            b.sync(&remote);
        } else {
            LATER.store(25 * 60 * 60 * 1000, Ordering::SeqCst);
            a.sync(&remote);
        }
        for text in ["first text", "first file", "late text", "late file"] {
            assert!(!is_there(&remote, &a, text), "{text}");
        }
        assert!(is_there(&remote, &a, "precious"));
    }
}

/// The storage holds back that a computer was removed. Somebody who does not know that must not write
/// contents again so that the removed one can read them.
#[test]
fn contents_are_not_written_again_for_a_removed_computer() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    let erased = a.save("to be erased");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let thief = a.invite(&remote, "Thief");
    a.sync(&remote);
    b.sync(&remote);
    let before = remote.names("packs/");
    let old = packs(&remote, &a);
    setup::remove_computer(&mut a.opened.store, thief.opened.store.me()).unwrap();
    a.save("not for the thief");
    a.sync(&remote);
    let mut held_back = BTreeMap::new();
    let mut contents = Pack::default();
    for name in new_packs(&remote, &before) {
        let data = remote.files.lock().unwrap().remove(&name).unwrap();
        held_back.insert(name, data);
    }
    let Opened { store, ring } = &a.opened;
    let new = held_back.values();
    let new = new.map(|data| Pack::open(store.vault(), ring.keys(), data).unwrap());
    for pack in new.chain(old.into_iter().map(|(_, pack)| pack)) {
        contents.blobs.extend(pack.blobs);
    }
    let name = format!("packs/{}.age", "f".repeat(32));
    remote.put_new(&name, &seal(&contents, &a)).unwrap();
    b.sync(&remote);
    b.opened.store.forget(&Who::Person, &erased).unwrap();
    b.sync(&remote);
    assert!(is_there(&remote, &b, "not for the thief"));
    assert!(!is_there(&remote, &thief, "not for the thief"));
    // Now it hears of everything.
    remote.files.lock().unwrap().extend(held_back);
    for _ in 0..2 {
        b.sync(&remote);
    }
    assert_eq!(b.texts(), BTreeSet::from(["not for the thief".to_owned()]));
    assert!(!is_there(&remote, &b, "to be erased"));
    assert!(!is_there(&remote, &thief, "not for the thief"));
}

#[test]
fn a_server_without_sizes_is_not_read_again_and_again() {
    let (mut a, _) = Computer::first("A");
    let liar = Liar {
        files: Memory::default(),
        notes: a.dir.path().join("vault/remote.json"),
        fetched: Mutex::default(),
    };
    let mut sync = |text: Option<&str>| {
        text.map(|text| a.save(text));
        sync(&mut a.opened.store, &mut a.opened.ring, &liar).unwrap()
    };
    for text in ["one", "two"] {
        assert_eq!(sync(Some(text)).unreadable, 0);
    }
    // The files of the last run are looked at once more, because their sizes were known until now.
    sync(None);
    let names = liar.files.names("");
    liar.files.calls.store(0, Ordering::SeqCst);
    assert_eq!(sync(None), Report::default());
    assert!(liar.files.calls.load(Ordering::SeqCst) <= 5);
    assert_eq!(liar.files.names(""), names);
}

#[test]
fn a_marker_that_is_lost_or_damaged_is_written_again() {
    const NAME: &str = "mytopus.json";
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let marker = remote.get(NAME, u64::MAX).unwrap();
    for left in [None, Some(0), Some(10)] {
        let mut files = remote.files.lock().unwrap();
        files.remove(NAME);
        files.extend(left.map(|len| (NAME.to_owned(), marker[..len].to_vec())));
        drop(files);
        // Whoever has never been here can't know what this place is.
        let (mut stranger, _) = Computer::first("Stranger");
        let result = stranger.try_sync(&remote);
        assert!(matches!(result, Err(SyncError::Incomplete)));
        assert_ne!(remote.get(NAME, u64::MAX).ok().as_ref(), Some(&marker));
        assert_eq!(a.sync(&remote), Report::default());
        assert_eq!(remote.get(NAME, u64::MAX).unwrap(), marker);
    }
    assert_eq!(restored(&remote, &kit).unwrap(), a.texts());

    // Another folder has the same name, for example when a drive is not connected.
    let other = Memory::default();
    let (mut stranger, _) = Computer::first("Stranger");
    stranger.sync(&other);
    other.delete(NAME).unwrap();
    let names = other.names("");
    assert!(matches!(a.try_sync(&other), Err(SyncError::Incomplete)));
    assert_eq!(other.names(""), names);
}

#[test]
fn the_first_record_is_sent_again_when_it_is_lost_or_wrong() {
    const NAME: &str = "brain.age";
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let good = remote.get(NAME, u64::MAX).unwrap();
    let (stranger, _) = Computer::first("Stranger");
    let other = serde_json::to_vec(stranger.opened.store.signed_genesis()).unwrap();
    let ours = a.opened.ring.keys().next().unwrap();
    let theirs = stranger.opened.ring.keys().next().unwrap();
    let wrong = [
        None,
        Some(good[..good.len() / 2].to_vec()),
        Some(theirs.seal(&other).unwrap()),
        Some(ours.seal(&other).unwrap()),
    ];
    for (n, wrong) in wrong.into_iter().enumerate() {
        let mut files = remote.files.lock().unwrap();
        files.remove(NAME);
        files.extend(wrong.map(|data| (NAME.to_owned(), data)));
        drop(files);
        a.save(&format!("later {n}"));
        a.sync(&remote);
        let result = restored(&remote, &kit).map_err(|e| e.to_string());
        assert_eq!(result, Ok(a.texts()));
        a.sync(&remote);
    }
}

#[test]
fn a_damaged_key_of_the_recovery_kit_is_sent_again() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    let holder = kit.public().id();
    let names = remote.names("keys/");
    let name = names.iter().find(|n| n.contains(holder.as_str())).unwrap();
    for how in ["cut", "empty", "too large"] {
        match how {
            "cut" => cut_in_half(&remote, name),
            _ => {
                let len = if how == "empty" { 0 } else { 100_000 };
                let mut files = remote.files.lock().unwrap();
                files.insert(name.clone(), vec![b'x'; len]);
            }
        }
        a.save(how);
        a.sync(&remote);
        let result = restored(&remote, &kit).map_err(|e| e.to_string());
        assert_eq!(result, Ok(a.texts()), "{how}");
        a.sync(&remote);
    }
}

/// One byte of a key is wrong, and its length is right. Only its owner can notice that.
#[test]
fn a_key_that_does_not_open_makes_room_for_a_good_one() {
    static LATER: AtomicI64 = AtomicI64::new(0);
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let c = a.invite(&remote, "C");
    b.sync(&remote);
    let before = remote.names("keys/");
    setup::remove_computer(&mut a.opened.store, c.opened.store.me()).unwrap();
    a.save("precious");
    a.sync(&remote);
    let me = b.opened.store.me().as_str();
    let is_new = |name: &&String| name.contains(me) && !before.contains(name);
    let names = remote.names("keys/");
    let name = names.iter().find(is_new).unwrap();
    let mut files = remote.files.lock().unwrap();
    *files.get_mut(name).unwrap().last_mut().unwrap() ^= 1;
    drop(files);
    b.opened
        .store
        .set_clock(|| now_ms() + LATER.load(Ordering::SeqCst));
    let mut minutes = 0;
    while b.texts() != a.texts() {
        b.sync(&remote);
        a.sync(&remote);
        LATER.fetch_add(60_000, Ordering::SeqCst);
        minutes += 1;
        assert!(minutes < 60, "nothing happens");
    }
    // It could have been still on its way, so it was not deleted at once.
    assert!(minutes > 5);
}
