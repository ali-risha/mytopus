//! Files in the storage that are wrong, damaged or lost. Each test says what should happen, so each
//! one fails as long as the problem is there.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use common::{Computer, Memory};
use mytopus_core::blobs::Blob;
use mytopus_core::ids::random_bytes;
use mytopus_core::keychain::in_file;
use mytopus_core::keys::SecretKey;
use mytopus_core::op::{Op, Signed};
use mytopus_core::pack::Pack;
use mytopus_core::remote::{Remote, RemoteError, RemoteFile};
use mytopus_core::setup::{self, SetupError};
use mytopus_core::sync::sync;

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
/// very many receivers. Four times the size should take about four times as long, but takes
/// sixteen times as long. A file with changes may have 72 megabytes.
#[test]
fn a_file_with_very_many_receivers_does_not_keep_a_computer_busy() {
    let time = |size: usize| {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.sync(&remote);
        let mut file = b"age-encryption.org/v1\n".to_vec();
        file.extend(b"-> x\n\n".repeat(size / 6));
        let name = format!("packs/{}.age", "0".repeat(32));
        remote.files.lock().unwrap().insert(name, file);
        let start = Instant::now();
        a.sync(&remote);
        start.elapsed()
    };
    let (small, large) = (time(5_000), time(20_000));
    assert!(large < small * 8, "5 kB: {small:?}, 20 kB: {large:?}");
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
fn a_damaged_pack_is_sent_again() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.sync(&remote);
    let before = remote.names("packs/");
    a.save("precious");
    a.sync(&remote);
    let new = remote.names("packs/");
    let new: Vec<_> = new.iter().filter(|n| !before.contains(n)).collect();
    assert_eq!(new.len(), 1);
    cut_in_half(&remote, new[0]);
    // The computer that has everything goes on for a long time.
    for i in 0..5 {
        a.save(&format!("later {i}"));
        a.sync(&remote);
    }
    assert_eq!(restored(&remote, &kit).unwrap(), a.texts());
}

#[test]
fn the_first_record_is_sent_again_when_it_is_lost() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("precious");
    a.sync(&remote);
    remote.files.lock().unwrap().remove("brain.age").unwrap();
    a.save("later");
    a.sync(&remote);
    let result = restored(&remote, &kit).map_err(|e| e.to_string());
    assert_eq!(result, Ok(a.texts()));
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
    cut_in_half(&remote, name);
    a.save("later");
    a.sync(&remote);
    let result = restored(&remote, &kit).map_err(|e| e.to_string());
    assert_eq!(result, Ok(a.texts()));
}
