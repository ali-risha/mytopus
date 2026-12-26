//! The files of an agent can be damaged, or made by somebody to do harm. Whatever is in them,
//! reading must end soon, with chats or with an error, and never with a crash.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use mytopus_agents::{AgentError, ChatRef, chats};
use mytopus_core::chat::{Chat, Role};
use proptest::prelude::{any, prop};
use proptest::sample::Index;
use rusqlite::{Connection, params};
use ruzstd::decoding::StreamingDecoder;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde_json::{Value, json};

use crate::support::{Files, Home, assert_nothing_hidden, assert_nothing_hidden_yet, check};
use crate::support::{link_folder, reader, said, sample};
use crate::{antigravity, cursor};

/// One of the ways in which an agent stores chats, with a good chat.
struct Example {
    agent: &'static str,
    files: Files,
}

impl Example {
    fn new(agent: &'static str, write: impl Fn(&Home)) -> Self {
        let home = Home::new();
        write(&home);
        let files = home.files();
        Self { agent, files }
    }

    fn text(agent: &'static str, path: &str, name: &str) -> Self {
        Self::new(agent, |home| {
            home.write(path, sample(agent, name));
        })
    }

    fn packed(agent: &'static str, path: &str, name: &str) -> Self {
        Self::new(agent, |home| {
            home.write(path, pack(&sample(agent, name)));
        })
    }

    /// The agent was closed, so there is only one file.
    fn database(agent: &'static str, path: &str, name: &str) -> Self {
        Self::new(agent, |home| {
            home.database(path, &sample(agent, name));
        })
    }

    fn home(&self) -> Home {
        let home = Home::new();
        for (path, content) in &self.files {
            home.write(path, content);
        }
        home
    }
}

fn examples() -> Vec<Example> {
    let rollout = ".codex/sessions/2026/05/01/rollout-2026-05-01T08-59-59-a.jsonl";
    let transcript = ".cursor/projects/p/agent-transcripts/a.jsonl";
    let cursor_app = ".config/Cursor/User/globalStorage/state.vscdb";
    let opencode = ".local/share/opencode/opencode.db";
    vec![
        Example::text("claude-code", ".claude/projects/p/a.jsonl", "current.jsonl"),
        Example::text("claude-code", ".claude/projects/p/a.jsonl", "old.jsonl"),
        Example::text("codex", rollout, "legacy.jsonl"),
        Example::text("codex", rollout, "bare.jsonl"),
        Example::packed("codex", &format!("{rollout}.zst"), "paginated.jsonl"),
        Example::new("antigravity", antigravity::write_all_files),
        Example::packed("dsh", ".dsh/sessions/p/a/session.v4.jsonl.zstd", "v4.jsonl"),
        Example::text("dsh", ".dsh/sessions/p/a/session.jsonl", "v1.jsonl"),
        Example::new("copilot", |home| {
            for name in ["events.jsonl", "workspace.yaml"] {
                let path = format!(".copilot/session-state/a/{name}");
                home.write(&path, sample("copilot", name));
            }
        }),
        Example::text("cursor", transcript, "transcript.jsonl"),
        Example::database("cursor", cursor_app, "new.sql"),
        Example::database("cursor", cursor_app, "old.sql"),
        Example::new("cursor", cursor::write_small_databases),
        Example::database("hermes", ".hermes/state.db", "new.sql"),
        Example::database("hermes", ".hermes/state.db", "old.sql"),
        Example::database("opencode", opencode, "new.sql"),
        Example::database("opencode", opencode, "old.sql"),
        Example::new("opencode", write_opencode_files),
    ]
}

/// A chat in the oldest format of OpenCode, with one file for each part.
fn write_opencode_files(home: &Home) {
    let time = json!({"created": 1_777_622_400_000_i64, "start": 1_777_622_400_000_i64});
    let tool = json!({"status": "completed", "input": {"path": "a"}, "output": "b", "time": time});
    for (path, content) in [
        (
            "session/p/a",
            json!({"id": "a", "title": "A", "directory": "/a", "revert": null, "time": time}),
        ),
        (
            "message/a/m",
            json!({"id": "m", "role": "user", "time": time}),
        ),
        (
            "message/a/n",
            json!({"id": "n", "role": "assistant", "time": time}),
        ),
        ("part/m/p", json!({"type": "text", "text": "Hello"})),
        (
            "part/n/p",
            json!({"type": "tool", "tool": "read", "state": tool}),
        ),
    ] {
        let path = format!(".local/share/opencode/storage/{path}.json");
        home.write(&path, content.to_string());
    }
}

fn pack(text: &str) -> Vec<u8> {
    compress_to_vec(text.as_bytes(), CompressionLevel::Fastest)
}

/// Reads everything that an agent has, and checks what is always true.
fn read_all(home: &Home, agent: &str) -> Vec<Chat> {
    // An error is fine, too.
    let listed = reader(agent).list(&home.machine).unwrap_or_default();
    let read = |listed: &ChatRef| {
        let chat = home.read(agent, listed).ok()?;
        assert_eq!(
            (chat.agent.as_str(), &chat.session),
            (agent, &listed.session)
        );
        assert!(chat.messages.len() <= 20_001);
        for message in &chat.messages {
            assert!(message.text.chars().count() < 200_100);
            assert_eq!(message.tool.is_some(), message.role == Role::Tool);
        }
        for time in [&chat.started, &chat.ended].into_iter().flatten() {
            assert!(time.len() == 20 && time.starts_with("20"), "{time}");
        }
        Some(chat)
    };
    listed.iter().filter_map(read).collect()
}

#[test]
fn every_agent_has_a_reader_and_an_example() {
    let agents: Vec<_> = chats::all().iter().map(|reader| reader.agent()).collect();
    let known = [
        "claude-code",
        "codex",
        "antigravity",
        "hermes",
        "dsh",
        "copilot",
        "cursor",
        "opencode",
    ];
    assert_eq!(agents, known);
    assert!(chats::by_agent("claude").is_none());
    let examples = examples();
    let covered: BTreeSet<_> = examples.iter().map(|example| example.agent).collect();
    assert_eq!(covered, BTreeSet::from(known));
    for example in examples {
        let home = example.home();
        let listed = home.list(example.agent);
        let chats = read_all(&home, example.agent);
        assert!(!chats.is_empty(), "{}", example.agent);
        for chat in &chats {
            assert!(!chat.messages.is_empty(), "{chat:?}");
            assert_nothing_hidden(chat);
        }
        // Reading changes nothing and leaves no traces.
        assert_eq!(home.list(example.agent), listed);
        assert!(home.files() == example.files, "{}", example.agent);
    }
}

#[test]
fn nothing_is_there_on_a_new_computer() {
    let home = Home::new();
    for reader in chats::all() {
        assert_eq!(reader.list(&home.machine).unwrap(), []);
    }
    assert_eq!(home.files(), []);
}

#[test]
fn files_can_end_anywhere() {
    for example in examples() {
        let home = example.home();
        for (path, content) in &example.files {
            for part in 0..12 {
                home.write(path, &content[..content.len() * part / 12]);
                let chats = read_all(&home, example.agent);
                chats.iter().for_each(assert_nothing_hidden_yet);
            }
            home.write(path, content);
        }
    }
}

/// What can be in the place of any value.
fn wrong_values() -> Vec<Value> {
    let deep = (0..100).fold(json!("x"), |inner, _| json!([inner]));
    vec![
        json!(null),
        json!(true),
        json!(-1),
        json!(u64::MAX),
        json!(1e300),
        json!(""),
        json!("\0\u{202e}<think><user_query>"),
        json!("x".repeat(3_000)),
        json!([]),
        json!([null, 5, "x", {"type": "text"}, {"type": 5, "text": []}]),
        json!({}),
        json!({"type": {"a": [1]}, "text": 5, "content": null}),
        deep,
    ]
}

/// The places of all values inside a JSON value, as JSON pointers.
fn places(value: &Value) -> Vec<String> {
    let mut places = vec![String::new()];
    let mut add = |name: &str, inner: &Value| {
        let name = name.replace('~', "~0").replace('/', "~1");
        let inner = self::places(inner).into_iter();
        places.extend(inner.map(|place| format!("/{name}{place}")));
    };
    match value {
        Value::Object(fields) => fields.iter().for_each(|(name, inner)| add(name, inner)),
        Value::Array(items) => {
            let items = items.iter().enumerate();
            items.for_each(|(number, inner)| add(&number.to_string(), inner));
        }
        _ => {}
    }
    places
}

/// The JSON value, with something else in one place.
fn with(value: &Value, place: &str, other: &Value) -> Value {
    let mut value = value.clone();
    *value.pointer_mut(place).unwrap() = other.clone();
    value
}

/// Every place in a line with every wrong value. Each has an id of its own, because a line that
/// was already there would not count.
fn damaged_lines(line: &str, wrong: &[Value]) -> Vec<String> {
    let mut lines = Vec::new();
    // The samples have lines without JSON, too.
    let mut line: Value = serde_json::from_str(line).unwrap_or_default();
    let first_id = line.to_string();
    for place in places(&line) {
        for other in wrong {
            for name in ["uuid", "id", "step_index"] {
                if let Some(id) = line.get_mut(name) {
                    *id = json!(format!("{} {first_id}", lines.len()));
                }
            }
            lines.push(with(&line, &place, other).to_string());
        }
    }
    lines
}

#[test]
fn every_value_in_a_line_can_be_wrong() {
    let wrong = wrong_values();
    for example in examples() {
        let home = example.home();
        let chat = home.list(example.agent).remove(0);
        let mut files = example.files.iter();
        let chat_file = files.find(|(path, _)| home.path(path) == chat.path);
        let (path, content) = chat_file.unwrap();
        if !path.contains(".jsonl") {
            continue;
        }
        let is_packed = !path.ends_with(".jsonl");
        let content = match is_packed {
            true => {
                let mut decoder = StreamingDecoder::new(&content[..]).unwrap();
                std::io::read_to_string(&mut decoder).unwrap()
            }
            false => String::from_utf8(content.clone()).unwrap(),
        };
        let count = |lines: &[String]| {
            let lines = lines.join("\n");
            match is_packed {
                true => home.write(path, pack(&lines)),
                false => home.write(path, lines),
            };
            let chats = read_all(&home, example.agent);
            chats.iter().map(|chat| chat.messages.len()).sum::<usize>()
        };
        let good: Vec<String> = content.lines().map(ToString::to_string).collect();
        let good_messages = count(&good);
        let lines = good.iter().map(|line| damaged_lines(line, &wrong));
        let lines: Vec<Vec<String>> = lines.collect();
        // The first line decides whether it is a chat of the person.
        for line in lines[0].iter().step_by(4) {
            count(std::slice::from_ref(line));
        }
        // Most damage is somewhere else than in the text, so many messages are still found.
        let messages: usize = lines.iter().map(|lines| count(lines)).sum();
        assert!(messages > 5 * good_messages, "{path}: {messages}");
        count(&lines.concat());
    }
}

#[test]
fn every_value_in_a_small_file_can_be_wrong() {
    let mut wrong = wrong_values().into_iter().cycle();
    for example in examples() {
        let home = example.home();
        for (path, content) in &example.files {
            if !path.ends_with(".json") {
                continue;
            }
            let value = serde_json::from_slice(content).unwrap();
            for place in places(&value) {
                for other in wrong.by_ref().take(5) {
                    home.write(path, with(&value, &place, &other).to_string());
                    read_all(&home, example.agent);
                }
            }
            home.write(path, content);
        }
    }
}

/// The names of all tables and their columns.
fn columns(database: &Connection) -> Vec<(String, String)> {
    let query = "SELECT t.name, c.name FROM sqlite_schema t, pragma_table_info(t.name) c
                 WHERE t.type = 'table'";
    let mut query = database.prepare(query).unwrap();
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.unwrap().map(Result::unwrap).collect()
}

/// The JSON values in a column, with the number of their row and all places in them.
fn json_values(database: &Connection, table: &str, column: &str) -> Vec<(i64, Value, Vec<String>)> {
    let query = format!("SELECT rowid, CAST(\"{column}\" AS TEXT) FROM \"{table}\"");
    let mut query = database.prepare(&query).unwrap();
    let mut rows = query.query([]).unwrap();
    let mut values = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        // Other data is not even text.
        let text: Option<String> = row.get(1).ok();
        let text = text.filter(|text| text.starts_with(['{', '[']));
        if let Some(value) = text.and_then(|text| serde_json::from_str(&text).ok()) {
            let places = places(&value);
            values.push((row.get(0).unwrap(), value, places));
        }
    }
    values
}

#[test]
fn every_value_in_a_database_can_be_wrong() {
    let wrong = wrong_values();
    for example in examples() {
        let home = example.home();
        let before = read_all(&home, example.agent);
        for (path, content) in &example.files {
            if !content.starts_with(b"SQLite") {
                continue;
            }
            let database = home.database(path, "");
            for (table, column) in columns(&database) {
                let run = |sql: &str| database.execute_batch(sql).unwrap();
                run(&format!(
                    "CREATE TEMP TABLE kept AS
                     SELECT rowid AS number, \"{column}\" AS value FROM \"{table}\""
                ));
                // In each round, there is something wrong in another place of every row.
                let values = json_values(&database, &table, &column);
                let rounds = values.iter().map(|(.., places)| places.len()).max();
                let change = format!("UPDATE \"{table}\" SET \"{column}\" = ?1 WHERE rowid = ?2");
                for round in 0..rounds.unwrap_or(0) {
                    run("BEGIN");
                    for (number, (row, value, places)) in values.iter().enumerate() {
                        let other = &wrong[(round + number) % wrong.len()];
                        let damaged = with(value, &places[round % places.len()], other);
                        let values = params![damaged.to_string(), row];
                        database.execute(&change, values).unwrap();
                    }
                    run("COMMIT");
                    read_all(&home, example.agent);
                }
                for round in 0..3 {
                    let change = format!(
                        "UPDATE OR IGNORE \"{table}\" SET \"{column}\" = CASE (rowid + {round}) % 5
                         WHEN 0 THEN NULL WHEN 1 THEN -1e300 WHEN 2 THEN '[[1]]'
                         WHEN 3 THEN 'x' ELSE x'00FF' END"
                    );
                    // This fails if the column can only hold numbers.
                    let _ = database.execute(&change, []);
                    read_all(&home, example.agent);
                }
                run(&format!(
                    "UPDATE \"{table}\" SET \"{column}\" =
                         (SELECT value FROM kept WHERE number = \"{table}\".rowid);
                     DROP TABLE kept;"
                ));
            }
            assert_eq!(read_all(&home, example.agent), before);
        }
    }
}

#[test]
fn random_bytes_never_cause_a_crash() {
    for example in examples() {
        let home = example.home();
        for (path, content) in &example.files {
            let bytes = prop::collection::vec(any::<u8>(), 0..3_000);
            check(10, (bytes, any::<bool>()), |(bytes, with_start)| {
                // With the right beginning, more of them is looked at.
                let start = &content[..content.len().min(100)];
                let start = if with_start { start } else { &[] };
                home.write(path, [start, &bytes].concat());
                read_all(&home, example.agent);
            });
            home.write(path, content);
        }
    }
}

#[test]
fn random_damage_never_causes_a_crash() {
    for example in examples() {
        let home = example.home();
        for (path, content) in &example.files {
            let change = (any::<Index>(), any::<u8>());
            check(20, prop::collection::vec(change, 1..12), |changes| {
                let mut damaged = content.clone();
                for (place, byte) in changes {
                    let place = place.index(damaged.len());
                    damaged[place] = byte;
                }
                home.write(path, damaged);
                read_all(&home, example.agent);
            });
            home.write(path, content);
        }
    }
}

#[test]
fn damaged_letters_do_not_hide_a_message() {
    let home = Home::new();
    let line =
        b"{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"A caf\xe9, please\"}}";
    home.write(".claude/projects/p/a.jsonl", line);
    let said = said(&home.read_one("claude-code"));
    assert_eq!(said, ["user: A caf\u{fffd}, please"]);
}

#[test]
fn no_link_is_followed() {
    for example in examples() {
        let home = example.home();
        let chat = &home.list(example.agent)[0];
        let folder = chat.path.parent().unwrap();
        fs::rename(folder, home.outside("elsewhere")).unwrap();
        link_folder(&home.outside("elsewhere"), folder);
        match reader(example.agent).list(&home.machine) {
            Ok(chats) => assert!(!chats.contains(chat), "{chats:?}"),
            Err(error) => assert!(matches!(error, AgentError::Link(_)), "{error}"),
        }
        let error = home.read(example.agent, chat).unwrap_err();
        assert!(matches!(error, AgentError::Link(_)), "{error}");
    }
}

#[test]
fn only_files_of_the_agent_are_read() {
    for example in examples() {
        let home = example.home();
        let chat = &home.list(example.agent)[0];
        let read = |path: &Path| {
            let path = path.to_path_buf();
            home.read(
                example.agent,
                &ChatRef {
                    path,
                    ..chat.clone()
                },
            )
        };
        let elsewhere = home.outside("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let elsewhere = elsewhere.join(chat.path.file_name().unwrap());
        fs::copy(&chat.path, &elsewhere).unwrap();
        let error = read(&elsewhere).unwrap_err();
        assert!(matches!(error, AgentError::Unknown { .. }), "{error}");

        // The file is gone, and then there is a folder in its place.
        fs::remove_file(&chat.path).unwrap();
        assert!(read(&chat.path).is_err());
        fs::create_dir(&chat.path).unwrap();
        assert!(read(&chat.path).is_err());
        if let Ok(chats) = reader(example.agent).list(&home.machine) {
            assert!(!chats.contains(chat), "{chats:?}");
        }
    }
}

#[test]
fn chats_that_are_too_large_are_shortened() {
    let line =
        |text: &str| format!(r#"{{"type":"user","message":{{"role":"user","content":"{text}"}}}}"#);
    let home = Home::new();
    let write = |lines: &[String]| home.write(".claude/projects/p/a.jsonl", lines.join("\n"));
    let many = (0..25_000).map(|number| line(&format!("message {number}")));
    write(&many.collect::<Vec<_>>());
    let all = said(&home.read_one("claude-code"));
    assert_eq!(all.len(), 20_001);
    assert_eq!(all[0], "user: message 0");
    assert_eq!(
        all[10_000],
        "mytopus: Mytopus left out 5000 messages here, because this chat is very long."
    );
    assert_eq!(all[20_000], "user: message 24999");

    let megabyte = " ".repeat(1024 * 1024);
    write(&[line("before"), line(&megabyte.repeat(65)), line("after")]);
    let note = "mytopus: Mytopus left out one entry here, because it is too large.";
    assert_eq!(
        said(&home.read_one("claude-code")),
        ["user: before", note, "user: after"]
    );

    // A small file that unpacks to far too much.
    let first = r#"{"type":"user/message","data":{"source":{"kind":"user"},"content":"before"}}"#;
    let more = pack(&format!("{megabyte}\n")).repeat(65);
    let packed = [pack(&format!("{first}\n")), more].concat();
    assert!(packed.len() < 300_000, "{}", packed.len());
    home.write(".dsh/sessions/p/a/session.v4.jsonl.zstd", packed);
    let note = "mytopus: Mytopus left out the rest of this chat, because it is too large.";
    assert_eq!(said(&home.read_one("dsh")), ["user: before", note]);
}
