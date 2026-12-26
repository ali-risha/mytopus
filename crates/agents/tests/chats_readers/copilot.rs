use crate::support::{Home, assert_nothing_hidden, facts, said, sample};

const AGENT: &str = "copilot";
const FOLDER: &str = ".copilot/session-state";

#[test]
fn a_current_chat() {
    let home = Home::new();
    home.write(
        &format!("{FOLDER}/c1/events.jsonl"),
        sample(AGENT, "events.jsonl"),
    );
    home.write(
        &format!("{FOLDER}/c1/workspace.yaml"),
        sample(AGENT, "workspace.yaml"),
    );
    home.write(&format!("{FOLDER}/c1/checkpoints/index.md"), "x");
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "c1");
    assert_eq!(
        facts(&chat),
        [
            "Lieder für den Winter",
            "/home/sara/Chor",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:02:02Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: Which songs did we sing in winter? ❄️",
            "view: Input:\npath: /home/sara/Chor/lieder.txt\n\nOutput:\n1. Stille Nacht\n2. ثلج",
            "assistant: Two songs: Stille Nacht and ثلج.",
            "user: [file]",
            "bash: Input:\ncommand: pdftotext noten.pdf\n\nError:\ncommand not found",
        ]
    );
}

#[test]
fn an_old_chat() {
    let home = Home::new();
    home.write(&format!("{FOLDER}/c1.jsonl"), sample(AGENT, "events.jsonl"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(facts(&chat)[..2], ["-", "/home/sara/Chor"]);
    assert_eq!(said(&chat).len(), 5);
}

#[test]
fn a_title_in_the_chat_wins() {
    let home = Home::new();
    let title = r#"{"id":"1","type":"session.title_changed","data":{"title":"From the chat"}}"#;
    home.write(&format!("{FOLDER}/a/events.jsonl"), title);
    let before = home.list(AGENT);
    home.write(&format!("{FOLDER}/a/workspace.yaml"), "summary: Older\n");
    assert_ne!(home.list(AGENT), before);
    assert_eq!(home.read_one(AGENT).title.as_deref(), Some("From the chat"));
    home.write(
        &format!("{FOLDER}/a/events.jsonl"),
        title.replace("title_changed", "idle"),
    );
    assert_eq!(home.read_one(AGENT).title.as_deref(), Some("Older"));
}

#[test]
fn only_chats_of_the_person_are_listed_and_only_once() {
    let mut home = Home::new();
    let folder = home
        .moved("COPILOT_HOME", "elsewhere")
        .join("session-state");
    let start = |more: &str| {
        format!(r#"{{"id":"1","type":"session.start","data":{{"sessionId":"x"{more}}}}}"#)
    };
    let write = |path: &str, content: String| {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    };
    write("new/events.jsonl", start(""));
    write("both/events.jsonl", start(""));
    write("both.jsonl", start(""));
    write("old.jsonl", start(""));
    write("empty/workspace.yaml", String::new());
    write("notes.txt", start(""));
    write(
        "helper/events.jsonl",
        start(r#","detachedFromSpawningParentSessionId":"new""#),
    );
    assert_eq!(home.sessions(AGENT), ["both", "new", "old"]);
    let chats = home.list(AGENT);
    let both = chats.iter().find(|chat| chat.session == "both").unwrap();
    assert!(both.path.ends_with("both/events.jsonl"));
}
