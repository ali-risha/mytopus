use std::fs;

use mytopus_agents::Os;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};

use crate::support::{Home, assert_nothing_hidden, facts, said, sample};

const AGENT: &str = "codex";
const DAY: &str = ".codex/sessions/2026/05/01";
const A: &str = "019a0000-0000-7000-8000-00000000000a";
const B: &str = "019b0000-0000-7000-8000-00000000000b";

fn meta(id: &str, more: &str) -> String {
    format!(
        r#"{{"timestamp":"2026-05-01T09:00:00Z","type":"session_meta","payload":{{"id":"{id}","cwd":"/w"{more}}}}}"#
    )
}

fn user(text: &str) -> String {
    format!(
        r#"{{"timestamp":"2026-05-01T09:00:01Z","type":"event_msg","payload":{{"type":"user_message","message":"{text}"}}}}"#
    )
}

#[test]
fn a_chat_with_messages_written_twice() {
    let home = Home::new();
    let path = format!("{DAY}/rollout-2026-05-01T08-59-59-{A}.jsonl");
    home.write(&path, sample(AGENT, "legacy.jsonl"));
    let index = format!(
        "{{\"id\":\"{A}\",\"thread_name\":\"Sugar\",\"updated_at\":\"2026-05-01T09:00:00Z\"}}\n\
         {{\"id\":\"{B}\",\"thread_name\":\"Other\"}}\n\
         {{\"id\":\"{A}\",\"thread_name\":\"Weniger süß\"}}\n\
         {{\"id\":\"{A}\",\"thread_name\":\" \"}}\n{{\"id\":"
    );
    home.write(".codex/session_index.jsonl", index);
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, A);
    assert_eq!(
        facts(&chat),
        [
            "Weniger süß",
            "/home/sara/Müsli",
            "2026-05-01T09:00:01Z",
            "2026-05-01T09:02:09Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: How much sugar is in this recipe? 🥣",
            "assistant: I'll read the recipe.",
            "exec_command: Input:\ncmd: cat rezept.txt\nworkdir: /home/sara/Müsli\n\nOutput:\nZucker: 40 g",
            "assistant: There are 40 g of sugar in it.",
            "user: اجعلها أقل حلاوة",
            "apply_patch: Input:\n*** Begin Patch\n*** Update File: rezept.txt\n-Zucker: 40 g\n+Zucker: 20 g\n*** End Patch\n\nOutput:\nSuccess.",
            "shop search: Input:\nquery: honey\n\nOutput:\n3 results\n[picture]",
            "web_search: Input:\ntype: search\nquery: less sugar",
            "assistant: Now it has half the sugar.",
        ]
    );
}

#[test]
fn a_chat_in_the_newest_format() {
    let home = Home::on(Os::Windows);
    let path = format!("{DAY}/rollout-2026-11-02T07-00-00-{B}.jsonl.zst");
    let packed = compress_to_vec(
        sample(AGENT, "paginated.jsonl").as_bytes(),
        CompressionLevel::Fastest,
    );
    home.write(&path, packed);
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(facts(&chat)[1], r"C:\Users\Jonas\Garten");
    assert_eq!(
        said(&chat),
        [
            "user: When do I plant tomatoes?",
            "assistant: After the middle of May.",
            "user: [picture]",
            "assistant: A nice bed. Is it in the sun?",
        ]
    );
}

#[test]
fn a_chat_of_the_first_versions() {
    let home = Home::new();
    let id = "5973b6c0-94b8-487b-a530-2aeb6098ae0e";
    let path = format!(".codex/sessions/2025/05/07/rollout-2025-05-07T17-24-21-{id}.jsonl");
    home.write(&path, sample(AGENT, "bare.jsonl"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(
        said(&chat),
        [
            "user: Name a river in Egypt",
            "shell: Input:\ncommand: bash -lc echo Nile\n\nOutput:\nNile",
            "assistant: The Nile, نهر النيل.",
        ]
    );
}

#[test]
fn only_chats_of_the_person_are_listed() {
    let home = Home::new();
    let write = |id: &str, more: &str| {
        let path = format!("{DAY}/rollout-2026-05-01T08-59-59-{id}.jsonl");
        home.write(&path, meta(id, more));
    };
    write("terminal", r#","source":"cli""#);
    write("editor", r#","source":"vscode","thread_source":"user""#);
    write("unknown", "");
    write("copy", r#","source":"cli","forked_from_id":"terminal""#);
    write("review", r#","source":{"subagent":"review"}"#);
    write(
        "helper",
        r#","source":{"subagent":{"thread_spawn":{"depth":1}}}"#,
    );
    write("memory", r#","source":{"internal":"memory"}"#);
    write(
        "guardian",
        r#","source":"cli","thread_source":"guardian_review""#,
    );
    write("child", r#","parent_thread_id":"terminal""#);
    home.write(&format!("{DAY}/rollout-broken.jsonl"), "{}");
    home.write(&format!("{DAY}/notes.txt"), "{}");
    home.write(
        ".codex/archived_sessions/rollout-2026-04-01T08-59-59-old.jsonl",
        meta("old", ""),
    );
    assert_eq!(
        home.sessions(AGENT),
        ["copy", "editor", "old", "terminal", "unknown"]
    );
}

#[test]
fn a_chat_with_several_files_is_listed_once() {
    let home = Home::new();
    let write = |name: &str, text: &str| {
        let lines = [meta("a", ""), user(text)].join("\n");
        home.write(&format!(".codex/{name}"), lines);
    };
    write(
        "archived_sessions/rollout-2026-05-09T08-00-00-a.jsonl",
        "archived",
    );
    write(
        "sessions/2026/05/01/rollout-2026-05-01T08-00-00-a.jsonl",
        "old",
    );
    write(
        "sessions/2026/05/03/rollout-2026-05-03T08-00-00-a_r2.jsonl",
        "new",
    );
    write(
        "sessions/2026/05/02/rollout-2026-05-02T08-00-00-a_r1.jsonl",
        "middle",
    );
    assert_eq!(said(&home.read_one(AGENT)), ["user: new"]);
}

#[test]
fn a_file_that_was_packed_after_it_was_listed_is_found() {
    let home = Home::new();
    let lines = [meta("a", ""), user("hi")].join("\n");
    let path = home.write(
        &format!("{DAY}/rollout-2026-05-01T08-00-00-a.jsonl"),
        &lines,
    );
    let listed = home.list(AGENT);
    fs::remove_file(&path).unwrap();
    let packed = compress_to_vec(lines.as_bytes(), CompressionLevel::Fastest);
    fs::write(path.with_extension("jsonl.zst"), packed).unwrap();
    assert_eq!(said(&home.read(AGENT, &listed[0]).unwrap()), ["user: hi"]);
    let listed = home.list(AGENT);
    fs::remove_file(path.with_extension("jsonl.zst")).unwrap();
    fs::write(&path, &lines).unwrap();
    assert_eq!(said(&home.read(AGENT, &listed[0]).unwrap()), ["user: hi"]);
}

#[test]
fn the_beginning_in_an_earlier_file_is_included() {
    let home = Home::new();
    let line =
        |ordinal: u32, line: String| line.replacen('{', &format!("{{\"ordinal\":{ordinal},"), 1);
    let base = |id: &str, end: u32| {
        format!(r#","history_base":{{"thread_id":"{id}","end_ordinal_exclusive":{end}}}"#)
    };
    let first = [
        line(0, meta("a", "")),
        line(1, user("one")),
        line(2, user("two")),
        line(3, user("UNDONE")),
    ];
    let second = [
        line(0, meta("a", &base("a", 3))),
        line(1, user("three")),
        line(2, user("UNDONE")),
    ];
    let third = [line(0, meta("a", &base("r1", 2))), line(1, user("four"))];
    home.write(
        &format!("{DAY}/rollout-2026-05-01T08-00-00-a.jsonl"),
        first.join("\n"),
    );
    home.write(
        &format!("{DAY}/rollout-2026-05-01T09-00-00-a_r1.jsonl"),
        second.join("\n"),
    );
    home.write(
        &format!("{DAY}/rollout-2026-05-01T10-00-00-a_r2.jsonl"),
        third.join("\n"),
    );
    let chat = home.read_one(AGENT);
    assert_eq!(
        said(&chat),
        ["user: one", "user: two", "user: three", "user: four"]
    );

    // Files that refer to each other in a circle, and a beginning that is gone.
    let note = "mytopus: Mytopus could not read the beginning of this chat.";
    for id in ["r2", "r1"] {
        home.write(
            &format!("{DAY}/rollout-2026-05-01T08-00-00-a.jsonl"),
            [meta("a", &base(id, 9)), user("one")].join("\n"),
        );
        assert_eq!(
            said(&home.read_one(AGENT)),
            [note, "user: one", "user: three", "user: four"]
        );
    }
    fs::remove_file(home.path(&format!("{DAY}/rollout-2026-05-01T09-00-00-a_r1.jsonl"))).unwrap();
    assert_eq!(said(&home.read_one(AGENT)), [note, "user: four"]);
}

#[test]
fn a_new_title_changes_the_stamp() {
    let home = Home::new();
    home.write(
        &format!("{DAY}/rollout-2026-05-01T08-00-00-a.jsonl"),
        user("hi"),
    );
    let before = home.list(AGENT);
    home.write(
        ".codex/session_index.jsonl",
        r#"{"id":"a","thread_name":"New"}"#,
    );
    assert_ne!(home.list(AGENT), before);
    assert_eq!(home.read_one(AGENT).title.as_deref(), Some("New"));
}
