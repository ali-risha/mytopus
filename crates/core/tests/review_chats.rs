//! Saved chats after a removal, after a crash and after a loss in the storage. Each test says what
//! should happen, so each one fails as long as the problem is there.

mod common;

use common::{Computer, Memory};
use mytopus_core::chat::{Chat, Message, Role};
use mytopus_core::chats::{ChatInfo, Chats, NewChat};
use mytopus_core::items::Who;
use mytopus_core::keychain::in_file;
use mytopus_core::setup;
use mytopus_core::spaces::{ChatMode, PERSONAL};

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

/// The program ends after the old file of a chat was deleted, and before the list was written.
#[test]
fn a_crash_does_not_hide_a_chat() {
    let (a, _) = Computer::first("A");
    a.chats().save(&[chat("s", &["Hi", "Hello"])]).unwrap();
    let id = a.list()[0].id.clone();
    let index = a.dir.path().join("vault/chats/index.age");
    let before = std::fs::read(&index).unwrap();
    a.chats()
        .move_to(&Who::Person, std::slice::from_ref(&id), "work")
        .unwrap();
    std::fs::write(&index, before).unwrap();

    let again = setup::open(a.dir.path(), &*a.keychain).unwrap();
    let chats = Chats::new(&again.store, &again.ring);
    assert_eq!(chats.list(&Who::Person).unwrap().len(), 1);
    let read = chats.read(&Who::Person, &id).map(|(_, m)| m.len());
    assert_eq!(read.map_err(|e| e.to_string()), Ok(2));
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
