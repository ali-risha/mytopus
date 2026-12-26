//! Files that are wrong, damaged or lost, in the storage or on a computer.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use common::{Computer, Memory};
use mytopus_core::blobs::Blob;
use mytopus_core::ids::random_bytes;
use mytopus_core::items::{Draft, Who};
use mytopus_core::keychain::in_file;
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Kind, Op, Signed};
use mytopus_core::pack::Pack;
use mytopus_core::remote::{Remote, RemoteError, RemoteFile};
use mytopus_core::setup::{self, SetupError};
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
    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let opened = setup::recover(dir.path(), &*keychain, remote, kit, "New")?;
    let computer = Computer {
        opened,
        keychain,
        dir,
    };
    Ok(computer.texts())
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
