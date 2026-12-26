use crate::support::{Home, assert_nothing_hidden, facts, make_older, said, sample};

const AGENT: &str = "claude-code";
const FOLDER: &str = ".claude/projects/-home-sara-B-ckerei";

#[test]
fn a_current_chat() {
    let home = Home::new();
    let path = format!("{FOLDER}/7d0f3c52-1111-4222-8333-444455556666.jsonl");
    home.write(&path, sample(AGENT, "current.jsonl"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.agent, AGENT);
    assert_eq!(chat.session, "7d0f3c52-1111-4222-8333-444455556666");
    assert_eq!(
        facts(&chat),
        [
            "Webseite für die Bäckerei",
            "/home/sara/Bäckerei",
            "2026-05-01T08:00:00Z",
            "2026-05-01T08:03:05Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: /plan a web page for my bakery",
            "assistant: I'll look at what is there already. 🥐",
            "Bash: Input:\ncommand: ls -la\ndescription: List files\n\nOutput:\nindex.html\npreise.csv",
            "Read: Input:\nfile_path: /home/sara/Bäckerei/logo.png\n\nOutput:\n[picture]",
            "user: Please use warm colours",
            "user: اكتب قائمة الأسعار بالعربية من فضلك",
            "mcp__shop__prices: Error:\nnot allowed",
            "web_search: Input:\nquery: سعر الخبز",
            "user: ! open index.html",
            "Bash: Output:\nopened",
            "user: [picture]",
            "assistant: Your page is ready.",
        ]
    );
    // Written with another time zone in the sample.
    assert_eq!(chat.messages[5].at.as_deref(), Some("2026-05-01T08:00:14Z"));
}

#[test]
fn an_old_chat() {
    let home = Home::new();
    home.write(
        &format!("{FOLDER}/old-session.jsonl"),
        sample(AGENT, "old.jsonl"),
    );
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(
        facts(&chat),
        [
            "Packing list for the mountains",
            r"C:\Users\Jonas\Reise",
            "2025-06-02T18:00:01Z",
            "2025-06-02T18:01:00Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: What do I need for a week in the mountains?",
            "assistant: Boots, a rain jacket and a map.",
            "user: # I am afraid of heights",
        ]
    );
}

#[test]
fn only_chats_of_the_person_are_listed() {
    let home = Home::new();
    let line = r#"{"type":"user","message":{"role":"user","content":"hi"},"uuid":"1"}"#;
    for name in [
        "one.jsonl",
        "agent-ab12.jsonl",
        "one.orphaned-2026.jsonl",
        "one.superseded-1.jsonl",
        "notes.md",
        "one/subagents/agent-cd34.jsonl",
        "one/tool-results/two.jsonl",
        "folder.jsonl/three.jsonl",
    ] {
        home.write(&format!("{FOLDER}/{name}"), line);
    }
    home.write(&format!("{FOLDER}/empty.jsonl"), "");
    home.write(".claude/projects/four.jsonl", line);
    home.write(".claude/projects/other/five.jsonl", line);
    assert_eq!(home.sessions(AGENT), ["five", "one"]);
}

#[test]
fn a_chat_in_two_projects_is_listed_once() {
    let home = Home::new();
    let write = |project: &str, text: &str| {
        let line = format!(r#"{{"type":"user","message":{{"role":"user","content":"{text}"}}}}"#);
        home.write(&format!(".claude/projects/{project}/one.jsonl"), line)
    };
    write("a", "new");
    make_older(&write("b", "old"));
    assert_eq!(said(&home.read_one(AGENT)), ["user: new"]);
}

#[test]
fn the_folder_can_be_moved() {
    let mut home = Home::new();
    let line = r#"{"type":"user","message":{"role":"user","content":"hi"},"uuid":"1"}"#;
    home.write(&format!("{FOLDER}/here.jsonl"), line);
    let moved = home.moved("CLAUDE_CONFIG_DIR", "my settings");
    assert!(home.sessions(AGENT).is_empty());
    std::fs::create_dir_all(moved.join("projects/p")).unwrap();
    std::fs::write(moved.join("projects/p/there.jsonl"), line).unwrap();
    assert_eq!(home.sessions(AGENT), ["there"]);
    assert_eq!(said(&home.read_one(AGENT)), ["user: hi"]);
}
