//! Saved chats after a theft and after a loss in the storage.

mod common;

use std::collections::BTreeSet;
use std::io::Write;
use std::time::Duration;

use common::{Computer, Memory};
use flate2::{Compression, write::GzEncoder};
use mytopus_core::chat::{Chat, Message, Role};
use mytopus_core::chats::{ChatInfo, Chats, NewChat};
use mytopus_core::items::Who;
use mytopus_core::keychain::in_file;
use mytopus_core::op::Action;
use mytopus_core::setup;
use mytopus_core::spaces::{ChatMode, PERSONAL};
use mytopus_core::store::Writer;

fn chat(session: &str, texts: &[&str]) -> NewChat {
    let messages = texts.iter().enumerate().map(|(n, text)| Message {
        role: if n % 2 == 0 {
            Role::User
        } else {
            Role::Assistant
        },
        text: (*text).into(),
        at: None,
        tool: None,
    });
    NewChat {
        stamp: texts.len().to_string(),
        chat: Chat {
            agent: "codex".into(),
            session: session.into(),
            title: None,
            folder: None,
            started: Some("2026-12-01T10:00:00Z".into()),
            ended: None,
            messages: messages.collect(),
        },
        area: PERSONAL.into(),
        mode: ChatMode::Full,
    }
}

impl Computer {
    fn chats(&self) -> Chats<'_> {
        Chats::new(&self.opened.store, &self.opened.ring)
    }

    fn sync_all(&mut self, remote: &Memory) {
        self.sync(remote);
        self.chats().sync(remote).unwrap();
    }

    fn list(&self) -> Vec<ChatInfo> {
        self.chats().list(&Who::Person).unwrap()
    }

    /// What was said in the only chat.
    fn talk(&self) -> Vec<String> {
        let id = &self.list()[0].id;
        let (_, messages) = self.chats().read(&Who::Person, id).unwrap();
        messages.into_iter().map(|m| m.text).collect()
    }

    /// Write a version of a chat with any number into the storage, past the rules of the program.
    fn plant(&self, remote: &Memory, info: &ChatInfo, n: u32, text: &str) {
        let (store, ring) = (&self.opened.store, &self.opened.ring);
        let mut head = serde_json::to_value(info).unwrap();
        head["n"] = n.into();
        let message = serde_json::json!({ "role": "user", "text": text });
        let text = format!("{head}\n{message}");
        let parts = ["mytopus/chat/v1", store.vault().as_str(), &text];
        let seal = serde_json::json!({
            "mytopus": 1,
            "by": store.me(),
            "sig": store.key().sign(parts.join("\0").as_bytes()),
        });
        let mut zip = GzEncoder::new(Vec::new(), Compression::default());
        write!(zip, "{seal}\n{text}").unwrap();
        let key = ring.current(&store.state().membership).unwrap();
        let data = key.seal(&zip.finish().unwrap()).unwrap();
        let name = format!("chats/{}-{n}.age", info.id);
        remote.files.lock().unwrap().insert(name, data);
    }
}

/// Facts that were written before the first sync after a removal are encrypted with the new key.
#[test]
fn a_removed_computer_cannot_read_chats_that_are_sent_later() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let thief = a.invite(&remote, "Thief");
    a.chats()
        .save(&[chat("s", &["Where is the key?", "Under the stone."])])
        .unwrap();
    setup::remove_computer(&mut a.opened.store, thief.opened.store.me()).unwrap();
    a.sync_all(&remote);
    assert_eq!(remote.names("chats/").len(), 1);
    for (name, data) in &*remote.files.lock().unwrap() {
        if name.starts_with("chats/") {
            let mut keys = thief.opened.ring.keys();
            assert!(keys.all(|key| key.open(data, 1 << 20).is_err()), "{name}");
        }
    }
}

/// A stolen computer has shut out an old one, so for a while its vault key is the newest one, and the
/// others use it. Then the person removes the stolen computer from a time before that. Its key is not
/// one of the brain any more, and a computer that is added later never gets it. But that one still
/// gets everything that was written with it, also if the one who wrote it never comes back.
#[test]
fn files_outlive_a_key_that_does_not_count_any_more() {
    for is_author_back in [true, false] {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.sync(&remote);
        let mut b = a.invite(&remote, "B");
        let old = a.invite(&remote, "Old");
        let mut stolen = a.invite(&remote, "Stolen");
        let thief = stolen.opened.store.me().clone();
        for computer in [&mut a, &mut b, &mut stolen] {
            computer.sync_all(&remote);
        }
        let last = b.opened.store.heads().remove(&thief).unwrap_or_default();
        setup::remove_computer(&mut stolen.opened.store, old.opened.store.me()).unwrap();
        stolen.sync_all(&remote);
        a.sync_all(&remote);
        let current = |computer: &Computer| {
            let membership = &computer.opened.store.state().membership;
            computer
                .opened
                .ring
                .current(membership)
                .unwrap()
                .id()
                .clone()
        };
        let key = current(&a);
        let newest = a.opened.store.state().membership.epochs.last().unwrap();
        assert_eq!((&newest.key, &newest.by), (&key, &thief));
        a.save("written with that key");
        a.chats().save(&[chat("s", &["Hi", "Hello"])]).unwrap();
        a.sync_all(&remote);
        b.sync_all(&remote);

        let first = Action::DeviceRemove {
            device: thief,
            last,
        };
        let store = &mut b.opened.store;
        let me = store.me().clone();
        let actions = store.removals(&me, first, &BTreeSet::new());
        let sign = |w: &mut Writer| actions.iter().try_for_each(|x| w.add(x.clone()).map(drop));
        store.write(sign).unwrap();
        // Whatever fails on the way, nothing may be gone before it is there with another key.
        for calls in 1.. {
            remote.fail_after(calls);
            let is_done = b.try_sync(&remote).is_ok() && b.chats().sync(&remote).is_ok();
            remote.fail_after(0);
            if is_done {
                break;
            }
        }
        if is_author_back {
            a.sync_all(&remote);
            b.sync_all(&remote);
        }
        assert_ne!(current(&b), key);
        let mut epochs = b.opened.store.state().membership.epochs.iter();
        assert!(epochs.all(|epoch| epoch.key != key));

        let mut new = b.invite(&remote, "New");
        new.sync_all(&remote);
        assert_eq!(new.names(), ["A", "B", "New"]);
        assert!(new.opened.ring.get(&key).is_none());
        let texts = BTreeSet::from(["written with that key".into()]);
        assert_eq!(new.texts(), texts);
        assert_eq!(new.talk(), ["Hi", "Hello"]);
        assert!(
            new.opened
                .store
                .state()
                .membership
                .is_out(old.opened.store.me())
        );
    }
}

/// If the largest possible number counted, nobody could write a newer version after that one.
#[test]
fn a_stolen_computer_cannot_freeze_a_chat() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let stolen = a.invite(&remote, "Stolen");
    a.chats().save(&[chat("s", &["Hi", "Hello"])]).unwrap();
    a.sync_all(&remote);
    let info = a.list()[0].clone();
    for n in [u32::MAX, u32::MAX - 1] {
        stolen.plant(&remote, &info, n, "Nobody can change this any more");
    }
    b.sync_all(&remote);
    assert_eq!(b.talk(), ["Hi", "Hello"]);
    let longer = chat("s", &["Hi", "Hello", "How are you?"]);
    a.chats().save(&[longer]).unwrap();
    a.sync_all(&remote);
    b.sync_all(&remote);
    assert_eq!(a.talk(), ["Hi", "Hello", "How are you?"]);
    assert_eq!(b.talk(), a.talk());

    // The largest number that counts at this moment. As long as the computer belongs to the brain,
    // it may change chats, but the others can always go on after that.
    let now = u32::try_from(a.opened.store.now() / 1000).unwrap();
    stolen.plant(&remote, &info, now, "Changed");
    a.sync_all(&remote);
    assert_eq!(a.talk(), ["Changed"]);
    setup::remove_computer(&mut a.opened.store, stolen.opened.store.me()).unwrap();
    let longer = chat("s", &["Hi", "Hello", "How are you?", "Fine"]);
    a.chats().save(&[longer]).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    a.sync_all(&remote);
    b.sync_all(&remote);
    assert_eq!(a.talk(), ["Hi", "Hello", "How are you?", "Fine"]);
    assert_eq!(b.talk(), a.talk());
}

/// Part of the storage is lost, or a backup of it was restored. Everything else is sent again.
#[test]
fn chats_that_are_lost_in_the_storage_are_sent_again() {
    let remote = Memory::default();
    let (mut a, kit) = Computer::first("A");
    a.save("fact");
    a.sync(&remote);
    let backup = remote.files.lock().unwrap().clone();
    a.save("another fact");
    a.chats().save(&[chat("s", &["Hi", "Hello"])]).unwrap();
    a.sync_all(&remote);
    *remote.files.lock().unwrap() = backup;
    for _ in 0..3 {
        a.sync_all(&remote);
    }

    let dir = tempfile::tempdir().unwrap();
    let keychain = in_file(dir.path());
    let opened = setup::recover(dir.path(), &*keychain, &remote, &kit, "New").unwrap();
    let mut new = Computer {
        opened,
        keychain,
        dir,
    };
    new.sync_all(&remote);
    assert_eq!(new.texts(), a.texts());
    assert_eq!(new.list().len(), 1);
}

/// An upload was interrupted, or a disk is failing. Every computer that has the chat notices it.
#[test]
fn a_damaged_chat_in_the_storage_is_sent_again() {
    for sent_by_first in [true, false] {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("A");
        a.sync(&remote);
        let mut b = a.invite(&remote, "B");
        a.chats().save(&[chat("s", &["Hi", "Hello"])]).unwrap();
        a.sync_all(&remote);
        b.sync_all(&remote);
        let name = remote.names("chats/")[0].clone();
        let half = remote.files.lock().unwrap()[&name].len() / 2;
        let mut files = remote.files.lock().unwrap();
        files.get_mut(&name).unwrap().truncate(half);
        drop(files);
        let computer = if sent_by_first { &mut a } else { &mut b };
        for _ in 0..2 {
            computer.sync_all(&remote);
        }
        let mut new = a.invite(&remote, "New");
        new.sync_all(&remote);
        assert_eq!(new.talk(), ["Hi", "Hello"]);
        // From then on there is nothing to do any more.
        for computer in [&mut a, &mut b, &mut new] {
            computer.sync_all(&remote);
        }
        let files = remote.names("chats/");
        for computer in [&mut a, &mut b, &mut new] {
            computer.sync_all(&remote);
            assert_eq!(computer.talk(), ["Hi", "Hello"]);
        }
        assert_eq!(remote.names("chats/"), files);
        assert_eq!(files.len(), 1);
    }
}

/// Cloud drives bring files in any order. Here a chat comes before the news that the computer that
/// wrote it belongs to the brain.
#[test]
fn a_chat_that_comes_too_early_is_not_lost() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    b.sync(&remote);
    let before = remote.names("packs/");
    let mut c = a.invite(&remote, "C");
    c.chats().save(&[chat("s", &["Hi", "Hello"])]).unwrap();
    c.sync_all(&remote);
    let mut late = remote.files.lock().unwrap().clone();
    late.retain(|name, _| name.starts_with("packs/") && !before.contains(name));
    let is_late = |name: &String| late.contains_key(name);
    remote
        .files
        .lock()
        .unwrap()
        .retain(|name, _| !is_late(name));
    b.sync_all(&remote);
    assert!(b.list().is_empty());
    remote.files.lock().unwrap().extend(late);
    b.sync_all(&remote);
    assert_eq!(b.talk(), ["Hi", "Hello"]);
}
