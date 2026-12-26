use mytopus_agents::AgentError;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};

use crate::support::{Home, assert_nothing_hidden, facts, make_older, said, sample};

const AGENT: &str = "dsh";
const FOLDER: &str = ".dsh/sessions/--home-sara--";

/// Packs the first line alone and then a few lines at a time, as the program does.
fn packed(lines: &str) -> Vec<u8> {
    let (first, rest) = lines.split_once('\n').unwrap();
    let mut data = compress_to_vec(format!("{first}\n").as_bytes(), CompressionLevel::Fastest);
    let lines: Vec<&str> = rest.split_inclusive('\n').collect();
    for piece in lines.chunks(3) {
        data.extend(compress_to_vec(
            piece.concat().as_bytes(),
            CompressionLevel::Fastest,
        ));
    }
    data
}

#[test]
fn a_current_chat() {
    let home = Home::new();
    let content = packed(&sample(AGENT, "v4.jsonl"));
    home.write(&format!("{FOLDER}/s~002f1/session.v4.jsonl.zstd"), &content);
    home.write(&format!("{FOLDER}/s~002f1/session.v3.jsonl.zstd"), "old");
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "s/1");
    assert_eq!(
        facts(&chat),
        [
            "Noisy bike",
            "/home/sara/Fahrräder",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:00:06Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: My bike makes a noise 🚲",
            "assistant: Let me look at your notes.",
            "read: Input:\npath: notizen.md\n\nOutput:\nchain oiled in 2024",
            "assistant: ضع الزيت على السلسلة.",
            "user: [file]",
        ]
    );

    // The agent is just writing the last piece.
    let half = &content[..content.len() - 20];
    home.write(&format!("{FOLDER}/s~002f1/session.v4.jsonl.zstd"), half);
    assert!(said(&home.read_one(AGENT)).len() >= 3);
}

#[test]
fn a_damaged_file_keeps_its_beginning() {
    let home = Home::new();
    let whole = packed(&sample(AGENT, "v4.jsonl"));
    let path = format!("{FOLDER}/a/session.v4.jsonl.zstd");
    home.write(&path, &whole);
    let mut expected = said(&home.read_one(AGENT));
    home.write(&path, [&whole[..], b"damaged", &whole].concat());
    let note = "mytopus: Mytopus could not read some messages here, because the file of this chat \
                is damaged.";
    expected.push(note.to_string());
    assert_eq!(said(&home.read_one(AGENT)), expected);

    home.write(&path, "nothing of this is packed");
    let error = home.read(AGENT, &home.list(AGENT)[0]);
    assert!(matches!(error, Err(AgentError::Unknown { .. })));
}

#[test]
fn an_old_chat() {
    let home = Home::new();
    let sample = sample(AGENT, "v1.jsonl");
    for (folder, name, content) in [
        ("a", "session.jsonl.zstd", packed(&sample)),
        ("b", "session.v1.jsonl", sample.clone().into_bytes()),
        ("c", "session.v3.jsonl.zstd", packed(&sample)),
    ] {
        home.write(&format!(".dsh/sessions/_no-cwd/{folder}/{name}"), content);
    }
    let chats = home.list(AGENT);
    assert_eq!(chats.len(), 3);
    for chat in chats {
        let chat = home.read(AGENT, &chat).unwrap();
        assert_eq!(
            facts(&chat)[2..],
            ["2025-05-01T15:00:01Z", "2025-05-01T15:00:04Z"]
        );
        assert_eq!(
            said(&chat),
            [
                "user: List my recipes",
                "bash: Input:\ncommand: ls\n\nError:\nno such folder",
                "assistant: There are none.",
            ]
        );
    }
}

#[test]
fn a_chat_in_two_folders_is_listed_once() {
    let home = Home::new();
    let write = |folder: &str, text: &str| {
        let line = format!(
            r#"{{"type":"user/message","data":{{"source":{{"kind":"user"}},"content":"{text}"}}}}"#
        );
        home.write(&format!(".dsh/sessions/{folder}/a/session.v4.jsonl"), line)
    };
    write("x", "new");
    make_older(&write("y", "old"));
    assert_eq!(said(&home.read_one(AGENT)), ["user: new"]);
}

#[test]
fn only_chats_of_the_person_are_listed() {
    let home = Home::new();
    for (folder, more) in [
        ("own", ""),
        ("rewound", r#","origin":"rewind","delegationDepth":0"#),
        ("helper", r#","origin":"subagent""#),
        ("deep", r#","delegationDepth":2"#),
        ("gone~deleting-1", ""),
        ("odd~zz", ""),
    ] {
        let line = format!(r#"{{"type":"session","version":4,"id":"x"{more}}}"#);
        home.write(&format!("{FOLDER}/{folder}/session.v4.jsonl"), line);
    }
    home.write(".dsh/sessions/.segments/a/other.jsonl", "{}");
    home.write(&format!("{FOLDER}/notes.txt"), "x");
    assert_eq!(home.sessions(AGENT), ["odd~zz", "own", "rewound"]);
}
