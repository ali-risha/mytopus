use std::path::Path;

use rusqlite::Connection;

use crate::support::{Home, assert_nothing_hidden, facts, make_older, said, sample};

const AGENT: &str = "antigravity";
const CLI: &str = ".gemini/antigravity-cli";
const A: &str = "0a0a0a0a-1111-4222-8333-444455556666";
const B: &str = "0b0b0b0b-1111-4222-8333-444455556666";

fn logs(app: &str, session: &str) -> String {
    format!("{app}/brain/{session}/.system_generated/logs")
}

fn transcripts(home: &Home) {
    for name in ["transcript_full.jsonl", "transcript.jsonl"] {
        let path = format!("{}/{name}", logs(CLI, A));
        home.write(&path, sample(AGENT, name));
    }
}

/// What the app stores elsewhere: the title, the folder and the list of recent requests.
fn more_files(home: &Home) {
    let titles = format!(
        "CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT, preview TEXT);
         INSERT INTO conversation_summaries VALUES ('{A}', 'Garten im Sommer', 'x');"
    );
    home.database(format!("{CLI}/conversation_summaries.db"), &titles);
    let path = home.path(&format!("{CLI}/conversations/{A}.db"));
    origin(&path, "file:///home/sara/Garten%20%C3%9C", None);
    let entry = format!(r#"{{"display":"x","workspace":"/other","conversationId":"{B}"}}"#);
    home.write(&format!("{CLI}/history.jsonl"), entry);
}

/// Everything that the command line stores about one chat.
pub fn write_all_files(home: &Home) {
    transcripts(home);
    more_files(home);
}

/// The app's database of one chat, with a folder and maybe a parent.
fn origin(path: &Path, folder: &str, parent: Option<&str>) {
    let field = |number: u8, value: &[u8]| {
        let length = u8::try_from(value.len()).unwrap();
        [&[number << 3 | 2, length], value].concat()
    };
    let mut data = field(1, &field(1, folder.as_bytes()));
    if let Some(parent) = parent {
        data.extend(field(5, parent.as_bytes()));
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let database = Connection::open(path).unwrap();
    database
        .execute_batch("CREATE TABLE trajectory_metadata_blob(id TEXT DEFAULT 'main', data BLOB);")
        .unwrap();
    database
        .execute(
            "INSERT INTO trajectory_metadata_blob(data) VALUES (?1)",
            [data],
        )
        .unwrap();
}

#[test]
fn a_chat_with_the_full_transcript() {
    let home = Home::new();
    transcripts(&home);
    let before = home.list(AGENT);
    more_files(&home);
    assert_ne!(home.list(AGENT), before);
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, A);
    assert_eq!(
        facts(&chat),
        [
            "Garten im Sommer",
            "/home/sara/Garten Ü",
            "2026-07-01T08:00:00Z",
            "2026-07-01T08:01:00Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: Plan my garden 🌻",
            "assistant: I will look at your plan.",
            "view_file: Input:\nAbsolutePath: /home/sara/Garten/plan.md\n\nOutput:\nTomaten, طماطم",
            "run_command: Input:\nCommandLine: date\nWaitMsBeforeAsync: 500\n\nOutput:\nWed Jul 1",
            "shop_search: Input:\nquery: seeds\n\nOutput:\n12 kinds",
            "write_to_file: Input:\nTargetFile: /home/sara/Garten/neu.md\n\nError:\nno permission",
            "grep_search: Output:\nnothing found",
            "assistant: Here is your plan.",
            "user: شكرا",
        ]
    );
}

#[test]
fn a_chat_with_the_short_transcript() {
    let home = Home::new();
    home.write(
        &format!("{}/transcript.jsonl", logs(".gemini/antigravity", A)),
        sample(AGENT, "transcript.jsonl"),
    );
    home.write(
        ".gemini/antigravity/history.jsonl",
        format!(
            "{{\"display\":\"x\",\"workspace\":\"/other\",\"conversationId\":\"{B}\"}}\nnonsense\n\
             {{\"display\":\"x\",\"timestamp\":1,\"workspace\":\"/home/sara\",\"conversationId\":\"{A}\"}}"
        ),
    );
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(facts(&chat)[..2], ["-", "/home/sara"]);
    assert_eq!(
        said(&chat),
        [
            "user: What time is it?",
            "run_command: Input:\nCommandLine: date \"+%H\"\nWaitMsBeforeAsync: 500\n\nOutput:\n10",
            "assistant: It is ten o'clock.",
        ]
    );
}

#[test]
fn chats_of_subagents_are_left_out() {
    let home = Home::new();
    for session in [A, B] {
        home.write(
            &format!("{}/transcript.jsonl", logs(CLI, session)),
            sample(AGENT, "transcript.jsonl"),
        );
    }
    let path = |session| home.path(&format!("{CLI}/conversations/{session}.db"));
    origin(&path(A), "file:///a", Some(A));
    assert_eq!(home.sessions(AGENT), [A, B]);
    origin(&path(B), "file:///a", Some(A));
    assert_eq!(home.sessions(AGENT), [A]);
    std::fs::write(path(B), "damaged").unwrap();
    assert_eq!(home.sessions(AGENT), [A, B]);
}

#[test]
fn a_chat_is_left_for_later_while_its_database_is_busy() {
    let home = Home::new();
    for session in [A, B] {
        let path = format!("{}/transcript.jsonl", logs(CLI, session));
        home.write(&path, sample(AGENT, "transcript.jsonl"));
    }
    let database = format!("{CLI}/conversations/{B}.db");
    origin(&home.path(&database), "file:///a", None);
    let change = home.start_change(&database);
    assert_eq!(home.sessions(AGENT), [A]);
    std::fs::remove_file(change).unwrap();
    assert_eq!(home.sessions(AGENT), [A, B]);
}

#[test]
fn the_same_chat_in_two_apps_is_listed_once() {
    let home = Home::new();
    let write = |app: &str, text: &str| {
        let line = format!(
            r#"{{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","content":"{text}"}}"#
        );
        home.write(&format!("{}/transcript.jsonl", logs(app, A)), line)
    };
    make_older(&write(CLI, "old"));
    write(".gemini/antigravity-ide", "new");
    assert_eq!(said(&home.read_one(AGENT)), ["user: new"]);

    // It is enough if one of the apps knows that it is the chat of a subagent.
    let path = format!("{CLI}/conversations/{A}.db");
    origin(&home.path(&path), "file:///a", Some(B));
    assert!(home.list(AGENT).is_empty());
}
