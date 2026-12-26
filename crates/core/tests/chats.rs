//! Saved chats on whole computers that share a storage place.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use common::{Computer, Memory};
use mytopus_core::chat::{Chat, Message, Role};
use mytopus_core::chats::{ChatError, ChatInfo, ChatReport, Chats, NewChat, continue_text, erase};
use mytopus_core::ids::ChatId;
use mytopus_core::items::Who;
use mytopus_core::op::Action;
use mytopus_core::spaces::{ChatMode, PERSONAL, SpaceDraft};

fn message(role: Role, text: &str) -> Message {
    Message {
        role,
        text: text.into(),
        at: None,
        tool: (role == Role::Tool).then(|| "shell".to_owned()),
    }
}

/// A chat that starts with a question and has one answer for each text.
fn chat(session: &str, question: &str, answers: &[&str]) -> NewChat {
    let mut messages = vec![message(Role::User, question)];
    messages.extend(answers.iter().map(|a| message(Role::Assistant, a)));
    NewChat {
        stamp: messages.len().to_string(),
        chat: Chat {
            agent: "claude-code".into(),
            session: session.into(),
            title: None,
            folder: Some("/home/someone/site".into()),
            started: Some("2026-12-01T10:00:00Z".into()),
            ended: Some(format!("2026-12-01T10:{:02}:00Z", messages.len())),
            messages,
        },
        area: PERSONAL.into(),
        mode: ChatMode::Full,
    }
}

fn agent(name: &str) -> Who {
    Who::Agent {
        id: name.into(),
        session: "now".into(),
    }
}

impl Computer {
    fn chats(&self) -> Chats<'_> {
        Chats::new(&self.opened.store, &self.opened.ring)
    }

    fn sync_all(&mut self, remote: &Memory) -> ChatReport {
        self.sync(remote);
        self.chats().sync(remote).unwrap()
    }

    fn list(&self) -> Vec<ChatInfo> {
        self.chats().list(&Who::Person).unwrap()
    }

    /// The texts of all chats by session.
    fn talks(&self) -> BTreeMap<String, Vec<String>> {
        let one = |info: ChatInfo| {
            let (_, messages) = self.chats().read(&Who::Person, &info.id).unwrap();
            let texts = messages.into_iter().map(|m| m.text).collect();
            (info.session, texts)
        };
        self.list().into_iter().map(one).collect()
    }

    fn id(&self, session: &str) -> ChatId {
        let mut list = self.list().into_iter();
        list.find(|c| c.session == session).unwrap().id
    }
}

/// All files below a folder that contain a text.
fn files_with(dir: &Path, text: &str) -> Vec<String> {
    let files = walkdir::WalkDir::new(dir).into_iter().map(Result::unwrap);
    files
        .filter(|f| f.file_type().is_file())
        .filter(|f| {
            let data = std::fs::read(f.path()).unwrap();
            data.windows(text.len()).any(|w| w == text.as_bytes())
        })
        .map(|f| f.path().display().to_string())
        .collect()
}

#[test]
fn chats_reach_all_computers_and_nothing_is_readable() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Desk");
    let first = chat(
        "first-session",
        "How do I bake Käsekuchen?",
        &["With quark."],
    );
    assert_eq!(a.chats().save(std::slice::from_ref(&first)).unwrap(), 1);
    assert_eq!(a.chats().save(&[first]).unwrap(), 0);
    let mut b = a.invite(&remote, "Laptop");
    let report = a.sync_all(&remote);
    assert_eq!((report.sent, report.received), (1, 0));
    assert_eq!(b.sync_all(&remote).received, 1);
    assert_eq!(b.talks(), a.talks());
    let info = &b.list()[0];
    assert_eq!(info.title, "How do I bake Käsekuchen?");
    assert_eq!(info.computer, *a.opened.store.me());
    assert_eq!(info.messages, 2);

    // The chat goes on. There is only one file for it, everywhere.
    a.chats()
        .save(&[chat(
            "first-session",
            "How do I bake Käsekuchen?",
            &["With quark.", "And eggs."],
        )])
        .unwrap();
    a.sync_all(&remote);
    b.sync_all(&remote);
    assert_eq!(remote.names("chats/").len(), 1);
    assert_eq!(b.talks()["first-session"].len(), 3);
    assert_eq!(b.talks(), a.talks());
    for computer in [&a, &b] {
        let dir = computer.dir.path().join("vault/chats");
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 2);
    }

    // Nothing to do: nothing is sent and only two calls are made.
    remote.fail_after(0);
    assert_eq!(b.chats().sync(&remote).unwrap(), ChatReport::default());
    assert_eq!(remote.calls.load(std::sync::atomic::Ordering::SeqCst), 2);

    for secret in [
        "quark",
        "sekuchen",
        "claude-code",
        "/home/someone",
        "first-session",
    ] {
        assert_eq!(files_with(b.dir.path(), secret), [""; 0], "{secret}");
        for (name, data) in &*remote.files.lock().unwrap() {
            assert!(!name.contains(secret), "{name}");
            assert!(!data.windows(secret.len()).any(|w| w == secret.as_bytes()));
        }
    }
}

#[test]
fn how_much_is_kept() {
    let (a, _) = Computer::first("Desk");
    let long = "word ".repeat(2_000);
    let mut full = chat("full", "Please build it", &["On it.", "Done."]);
    full.chat.messages.insert(2, message(Role::Tool, &long));
    let mut summary = full.clone();
    summary.chat.session = "summary".into();
    summary.mode = ChatMode::Summaries;
    let mut nothing = full.clone();
    nothing.chat.session = "nothing".into();
    nothing.mode = ChatMode::Nothing;
    assert_eq!(a.chats().save(&[full, summary, nothing]).unwrap(), 2);

    let talks = a.talks();
    assert_eq!(talks.keys().collect::<Vec<_>>(), ["full", "summary"]);
    assert_eq!(talks["full"].len(), 4);
    assert!(talks["full"][2].len() < 2_100 && talks["full"][2].ends_with('…'));
    assert_eq!(talks["summary"], ["Please build it", "Done."]);
    let list = a.list();
    let summary = list.iter().find(|c| c.session == "summary").unwrap();
    assert!(summary.only_summary && summary.messages == 4);

    // A huge chat keeps its end.
    let part = "x".repeat(99_000);
    let mut huge = chat("huge", "start", &vec![part.as_str(); 200]);
    huge.chat.messages.push(message(Role::Assistant, "the end"));
    a.chats().save(&[huge]).unwrap();
    let huge = &a.talks()["huge"];
    assert!(huge.len() > 100 && huge.len() < 140);
    assert_eq!(huge.last().unwrap(), "the end");
}

#[test]
fn only_new_and_changed_chats_come_by_themselves() {
    let (a, _) = Computer::first("Desk");
    let found = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter()
            .map(|(s, t)| ((*s).into(), (*t).into()))
            .collect()
    };
    let set = |list: &[&str]| -> BTreeSet<String> { list.iter().map(|s| (*s).into()).collect() };
    let chats = a.chats();
    let old = found(&[("old", "1"), ("older", "1")]);
    assert_eq!(chats.changed("codex", &old, false).unwrap(), set(&[]));
    assert_eq!(chats.changed("codex", &old, false).unwrap(), set(&[]));
    let later = found(&[("old", "2"), ("older", "1"), ("new", "1")]);
    let changed = chats.changed("codex", &later, false).unwrap();
    assert_eq!(changed, set(&["old", "new"]));
    // On request, also the ones from before.
    let all = chats.changed("codex", &later, true).unwrap();
    assert_eq!(all, set(&["old", "older", "new"]));

    let mut new = chat("new", "Hi", &["Hello"]);
    new.chat.agent = "codex".into();
    new.stamp = "1".into();
    let mut off = new.clone();
    off.chat.session = "old".into();
    off.mode = ChatMode::Nothing;
    off.stamp = "2".into();
    chats.save(&[new, off]).unwrap();
    assert_eq!(chats.changed("codex", &later, false).unwrap(), set(&[]));
    let all = chats.changed("codex", &later, true).unwrap();
    assert_eq!(all, set(&["old", "older"]));
}

#[test]
fn agents_only_see_chats_of_areas_that_are_open_to_them() {
    let (mut a, _) = Computer::first("Desk");
    let work = SpaceDraft {
        title: "Work".into(),
        agents: Some(BTreeSet::from(["codex".into()])),
        ..SpaceDraft::default()
    };
    let work = a.opened.store.save_space(&Who::Person, work).unwrap();
    let mut secret = chat("work", "The plan for Zebra", &["Yes"]);
    secret.area = work;
    let open = chat("home", "Feed the zebra fish", &["Ok"]);
    a.chats().save(&[secret, open]).unwrap();
    let id = a.id("work");
    let sessions = |who: &Who| -> BTreeSet<String> {
        let list = a.chats().list(who).unwrap();
        list.into_iter().map(|c| c.session).collect()
    };
    assert_eq!(sessions(&agent("codex")).len(), 2);
    assert_eq!(sessions(&agent("cursor")), BTreeSet::from(["home".into()]));
    let read = a.chats().read(&agent("cursor"), &id);
    assert!(matches!(read, Err(ChatError::NotFound)));
    let hits = |who: &Who| a.chats().search(who, "zebra", |_| true).unwrap();
    assert_eq!(hits(&Who::Person).len(), 2);
    let hits = hits(&agent("cursor"));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].text.as_deref(), Some("Feed the zebra fish"));

    // The person moves it. It also stays there when it goes on.
    let moved = a
        .chats()
        .move_to(&agent("codex"), std::slice::from_ref(&id), PERSONAL);
    assert!(matches!(moved, Err(ChatError::PersonOnly)));
    a.chats().move_to(&Who::Person, &[id], PERSONAL).unwrap();
    assert_eq!(a.chats().list(&agent("cursor")).unwrap().len(), 2);
    let mut longer = chat("work", "The plan for Zebra", &["Yes", "And more"]);
    longer.area = "work".into();
    a.chats().save(&[longer]).unwrap();
    assert_eq!(a.chats().list(&agent("cursor")).unwrap().len(), 2);
}

#[test]
fn searching() {
    let (a, _) = Computer::first("Desk");
    let mut list: Vec<NewChat> = (0..40)
        .map(|i| chat(&format!("s{i}"), "Tell me about trees", &["They grow."]))
        .collect();
    list.push(chat(
        "best",
        "Which database?",
        &["Use SQLite here, it needs no server. SQLite is enough."],
    ));
    list.push(chat("weak", "Something else", &["Not sqlite again"]));
    for part in list.chunks(20) {
        a.chats().save(part).unwrap();
    }
    let search = |query: &str| a.chats().search(&Who::Person, query, |_| true).unwrap();
    let hits = search("sqlite server");
    let order: Vec<&str> = hits.iter().map(|h| h.info.session.as_str()).collect();
    assert_eq!(order, ["best", "weak"]);
    assert!(hits[0].text.as_ref().unwrap().starts_with("Use SQLite"));
    assert_eq!(search("trees").len(), 40);
    assert!(search("nowhere").is_empty() && search(" ").is_empty());
    let one = a
        .chats()
        .search(&Who::Person, "trees", |c| c.session == "s7");
    assert_eq!(one.unwrap().len(), 1);
}

#[test]
fn erased_chats_are_gone_everywhere_and_stay_away() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Desk");
    let mut b = a.invite(&remote, "Laptop");
    let list = [
        chat("s1", "Secret plan", &["Ok"]),
        chat("s2", "Cake", &["Yes"]),
    ];
    a.chats().save(&list).unwrap();
    a.sync_all(&remote);
    b.sync_all(&remote);
    let id = b.id("s1");
    let opened = &mut b.opened;
    let by_agent = erase(&mut opened.store, &opened.ring, &agent("codex"), &id);
    assert!(matches!(by_agent, Err(ChatError::PersonOnly)));
    erase(&mut opened.store, &opened.ring, &Who::Person, &id).unwrap();
    assert_eq!(b.talks().len(), 1);
    b.sync_all(&remote);
    assert!(
        !remote
            .names("chats/")
            .iter()
            .any(|n| n.contains(id.as_str()))
    );
    a.sync_all(&remote);
    assert_eq!(a.talks().len(), 1);
    assert!(!files_named(a.dir.path(), id.as_str()));
    // The agent still has it, but it does not come back.
    let longer = chat("s1", "Secret plan", &["Ok", "More"]);
    assert_eq!(a.chats().save(&[longer]).unwrap(), 0);
    a.sync_all(&remote);
    assert_eq!(remote.names("chats/").len(), 1);
}

fn files_named(dir: &Path, part: &str) -> bool {
    let mut files = walkdir::WalkDir::new(dir).into_iter().map(Result::unwrap);
    files.any(|f| f.file_name().to_string_lossy().contains(part))
}

#[test]
fn a_removed_computer_leaves_its_chats_but_sends_no_new_ones() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Desk");
    let mut b = a.invite(&remote, "Laptop");
    b.chats().save(&[chat("s1", "From B", &["Ok"])]).unwrap();
    b.sync_all(&remote);
    a.sync_all(&remote);
    let id = b.opened.store.me().clone();
    let last = b.opened.store.heights().get(&id).copied().unwrap_or(0);
    let removal = Action::DeviceRemove { device: id, last };
    a.opened
        .store
        .write(|w| w.add(removal).map(|_| ()))
        .unwrap();
    a.sync_all(&remote);

    // It writes files itself, past its own program that would refuse to.
    let mut copy = Memory::default();
    *copy.files.get_mut().unwrap() = remote.files.lock().unwrap().clone();
    let fake = [
        chat("s1", "From B", &["Ok", "Changed by a thief"]),
        chat("s3", "New from a thief", &["Ok"]),
    ];
    b.chats().save(&fake).unwrap();
    for file in std::fs::read_dir(b.dir.path().join("vault/chats")).unwrap() {
        let file = file.unwrap();
        let name = file.file_name().to_string_lossy().into_owned();
        if name != "index.age" {
            let data = std::fs::read(file.path()).unwrap();
            let mut files = remote.files.lock().unwrap();
            files.entry(format!("chats/{name}")).or_insert(data);
        }
    }
    a.sync_all(&remote);
    let expected = BTreeMap::from([("s1".into(), vec!["From B".into(), "Ok".into()])]);
    assert_eq!(a.talks(), expected);

    // A computer that comes later gets the old chat, because A has signed it again.
    let mut c = a.invite(&remote, "New one");
    c.sync_all(&remote);
    assert_eq!(c.talks(), expected);
    assert!(b.try_sync(&remote).is_ok());
    assert_eq!(b.chats().sync(&remote).unwrap().sent, 0);
}

#[test]
fn the_same_chat_on_two_computers() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Desk");
    let mut b = a.invite(&remote, "Laptop");
    a.chats().save(&[chat("s", "Hi", &["from A"])]).unwrap();
    b.chats()
        .save(&[chat("s", "Hi", &["from B", "more"])])
        .unwrap();
    for _ in 0..3 {
        a.sync_all(&remote);
        b.sync_all(&remote);
        // Both read the agent's files again, as they do all the time.
        a.chats().save(&[chat("s", "Hi", &["from A"])]).unwrap();
        b.chats()
            .save(&[chat("s", "Hi", &["from B", "more"])])
            .unwrap();
    }
    a.sync_all(&remote);
    b.sync_all(&remote);
    a.sync_all(&remote);
    assert_eq!(a.talks()["s"], ["Hi", "from B", "more"]);
    assert_eq!(a.talks(), b.talks());
    assert_eq!(remote.names("chats/").len(), 1);
    let files = remote.names("chats/");
    a.sync_all(&remote);
    b.sync_all(&remote);
    assert_eq!(remote.names("chats/"), files);
}

#[test]
fn damaged_files_and_a_lost_list() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("Desk");
    a.chats().save(&[chat("s1", "One", &["Ok"])]).unwrap();
    a.sync_all(&remote);
    let name = remote.names("chats/")[0].clone();
    let next = name.replace("-1.age", "-9.age");
    let other = format!("chats/{}-1.age", ChatId::from_bytes(&[9; 32]));
    let good = remote.files.lock().unwrap()[&name].clone();
    for (name, data) in [
        // An old file under a new number, so that it looks newer.
        (next, good),
        (other, b"nonsense".to_vec()),
        ("chats/readme.txt".into(), b"hello".to_vec()),
    ] {
        remote.files.lock().unwrap().insert(name, data);
    }
    let mut b = a.invite(&remote, "Laptop");
    b.sync_all(&remote);
    assert_eq!(b.talks(), a.talks());
    assert_eq!(b.list().len(), 1);
    // Bad files are not fetched again and again.
    remote.fail_after(0);
    b.chats().sync(&remote).unwrap();
    assert_eq!(remote.calls.load(std::sync::atomic::Ordering::SeqCst), 2);

    // Without the list, or with a damaged one, everything is still there.
    let index = b.dir.path().join("vault/chats/index.age");
    for damage in [None, Some("nonsense")] {
        match damage {
            None => std::fs::remove_file(&index).unwrap(),
            Some(text) => std::fs::write(&index, text).unwrap(),
        }
        assert_eq!(b.talks(), a.talks());
        b.sync_all(&remote);
        assert_eq!(b.talks(), a.talks());
    }
    // The chat goes on although a wrong file with a high number is there.
    a.chats()
        .save(&[chat("s1", "One", &["Ok", "Two"])])
        .unwrap();
    a.sync_all(&remote);
    b.sync_all(&remote);
    assert_eq!(b.talks()["s1"].len(), 3);
}

#[test]
fn the_network_can_fail_at_any_time() {
    for calls in 1..30 {
        let remote = Memory::default();
        let (mut a, _) = Computer::first("Desk");
        let mut b = a.invite(&remote, "Laptop");
        a.sync(&remote);
        b.sync(&remote);
        let list: Vec<NewChat> = (0..5)
            .map(|i| chat(&format!("a{i}"), "Question", &["Answer"]))
            .collect();
        a.chats().save(&list).unwrap();
        b.chats()
            .save(&[chat("b", "Question", &["Answer"])])
            .unwrap();
        a.chats().sync(&remote).unwrap();
        remote.fail_after(calls);
        let first = b.chats().sync(&remote);
        let ended = first.is_ok();
        remote.fail_after(0);
        b.sync_all(&remote);
        a.sync_all(&remote);
        assert_eq!(a.talks().len(), 6, "after {calls} calls");
        assert_eq!(a.talks(), b.talks());
        assert_eq!(remote.names("chats/").len(), 6);
        if ended {
            return;
        }
    }
    panic!("it never finished");
}

#[test]
fn text_to_go_on_with_another_agent() {
    let (a, _) = Computer::first("Desk");
    let long = "y".repeat(20_000);
    let mut new = chat(
        "s",
        "Build the shop",
        &[&long, &long, &long, &long, "Cart is next."],
    );
    new.chat.messages.push(message(Role::Tool, "tool output"));
    a.chats().save(&[new]).unwrap();
    let (info, messages) = a.chats().read(&Who::Person, &a.id("s")).unwrap();
    let text = continue_text(&info, "Claude Code", &messages);
    assert!(text.contains("Cart is next.") && text.contains("`/home/someone/site`"));
    assert!(text.contains("earlier messages left out"));
    assert!(!text.contains("tool output") && text.len() < 32_000);
}
