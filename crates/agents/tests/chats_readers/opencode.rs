use std::collections::BTreeMap;

use mytopus_agents::AgentError;

use crate::support::{Home, assert_nothing_hidden, facts, reader, said, sample};

const AGENT: &str = "opencode";
const DATABASE: &str = ".local/share/opencode/opencode.db";

/// The stamp of each chat.
fn stamps(home: &Home) -> BTreeMap<String, String> {
    let chats = home.list(AGENT).into_iter();
    chats.map(|chat| (chat.session, chat.stamp)).collect()
}

#[test]
fn a_chat_in_the_newest_format() {
    let home = Home::new();
    // The agent stays open, so everything is still in the log beside the database.
    let _agent = home.database(DATABASE, &sample(AGENT, "new.sql"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "s1");
    assert_eq!(
        facts(&chat),
        [
            "Filme am Freitag",
            "/home/sara/Kino",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:00:09Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: Welche Filme laufen heute? 🎬",
            "assistant: Ich schaue nach.",
            "read: Input:\nfilePath: /home/sara/Kino/heute.txt\n\nOutput:\nMetropolis, 20 Uhr\n[file]",
            "bash: Input:\ncommand: curl kino.example\n\nError:\nno network",
            "webfetch: Input:\nurl: https://kino.example",
            "shell: Input:\ndate\n\nOutput:\nFri May 1",
            "user: [picture]",
            "assistant: Das ist ein Kinoplakat. عرض اليوم",
        ]
    );
}

#[test]
fn a_chat_in_the_older_format() {
    let home = Home::new();
    let _agent = home.database(DATABASE, &sample(AGENT, "old.sql"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "ses_1");
    assert_eq!(
        facts(&chat),
        [
            "Soup for ten",
            r"C:\Users\Sara\Küche",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:00:08Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: How much salt for ten people? 🍲",
            "read: Input:\nfilePath: C:\\Users\\Sara\\Küche\\soup.md\n\nOutput:\n1 teaspoon for 4",
            "bash: Input:\ncommand: calc 10/4\n\nError:\ncalc is unknown",
            "assistant: Two and a half teaspoons.",
            "user: [picture]",
            "assistant: قدر جميل!",
        ]
    );
}

#[test]
fn a_chat_in_files() {
    let home = Home::new();
    let write = |path: &str, content: &str| {
        home.write(
            &format!(".local/share/opencode/storage/{path}.json"),
            content,
        )
    };
    let session = r#"{"id":"ses_1","projectID":"p","directory":"/home/sara","title":"Old files",
                      "revert":{"messageID":"msg_3"},"time":{"created":1746086400000,"updated":1746086460000}}"#;
    write("session/p/ses_1", session);
    write(
        "session/p/ses_2",
        &session.replace("\"projectID\"", "\"parentID\":\"ses_1\",\"projectID\""),
    );
    write("session/p/ses_3", session);
    write("session/other/ses_4", "damaged");
    for session in ["ses_1", "ses_2", "ses_4"] {
        // The second message was created first.
        write(
            &format!("message/{session}/msg_2"),
            r#"{"id":"msg_2","role":"user","time":{"created":1746086401000}}"#,
        );
        write(
            &format!("message/{session}/msg_1"),
            r#"{"id":"msg_1","role":"assistant","time":{"created":1746086402000}}"#,
        );
        write(
            &format!("message/{session}/msg_3"),
            r#"{"id":"msg_3","role":"user","time":{"created":1746086403000}}"#,
        );
    }
    write("message/ses_1/msg_4", "[1, 2");
    write(
        "part/msg_2/prt_1",
        r#"{"type":"text","text":"Where is the moon?"}"#,
    );
    write(
        "part/msg_2/prt_2",
        r#"{"type":"text","text":"INJECTED","synthetic":true}"#,
    );
    write(
        "part/msg_1/prt_1",
        r#"{"type":"text","text":"Up there. 🌙"}"#,
    );
    write("part/msg_3/prt_1", r#"{"type":"text","text":"UNDONE"}"#);

    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "ses_1");
    assert_eq!(
        facts(&chat),
        [
            "Old files",
            "/home/sara",
            "2025-05-01T08:00:01Z",
            "2025-05-01T08:00:02Z"
        ]
    );
    assert_eq!(
        said(&chat),
        ["user: Where is the moon?", "assistant: Up there. 🌙"]
    );

    // As soon as there is a database, the files are only what it was made from.
    let _agent = home.database(DATABASE, "");
    assert!(home.list(AGENT).is_empty());
}

#[test]
fn every_change_of_a_chat_in_files_changes_its_stamp() {
    let home = Home::new();
    let write = |path: &str, content: &str| {
        home.write(
            &format!(".local/share/opencode/storage/{path}.json"),
            content,
        )
    };
    for session in ["ses_1", "other"] {
        write(&format!("session/p/{session}"), r#"{"id":"x"}"#);
        write(&format!("message/{session}/msg_1"), "{}");
        write(&format!("message/{session}/msg_2"), "{}");
    }
    let mut last = stamps(&home);
    assert_eq!(last.len(), 2, "{last:?}");
    assert_eq!(stamps(&home), last);
    let complete = r#"{"time":{"completed":1746086402000}}"#;
    for (path, content) in [
        ("session/p/ses_1", Some(r#"{"id":"x","title":"y"}"#)),
        ("message/ses_1/msg_2", Some(complete)),
        ("message/ses_1/msg_3", Some("{}")),
        ("message/ses_1/msg_1", None),
    ] {
        let file = write(path, content.unwrap_or("{}"));
        if content.is_none() {
            std::fs::remove_file(file).unwrap();
        }
        let now = stamps(&home);
        assert_ne!(now["ses_1"], last["ses_1"], "{path}");
        assert_eq!(now["other"], last["other"], "{path}");
        last = now;
    }
}

#[test]
fn a_chat_in_both_formats_is_listed_once() {
    let home = Home::new();
    let agent = home.database(DATABASE, &sample(AGENT, "new.sql"));
    agent.execute_batch(&sample(AGENT, "old.sql")).unwrap();
    assert_eq!(home.sessions(AGENT), ["s1", "ses_1"]);
    agent
        .execute_batch(
            "UPDATE session SET id = 's1' WHERE id = 'ses_1';
             UPDATE message SET session_id = 's1' WHERE session_id = 'ses_1';",
        )
        .unwrap();
    let chat = home.read_one(AGENT);
    assert_eq!(chat.title.as_deref(), Some("Filme am Freitag"));
}

#[test]
fn every_change_of_a_chat_changes_its_stamp() {
    for (file, session, changes) in [
        (
            "new.sql",
            "s1",
            [
                "UPDATE session_v2 SET title = 'x' WHERE id = 's1'",
                "UPDATE session_v2 SET revert = NULL WHERE id = 's1'",
                "UPDATE session_message SET data = '{}', time_updated = 1777622600000 WHERE id = 'm08'",
                "INSERT INTO session_part VALUES ('m08', 's1', 1, 'text', NULL, 1, 1, '{}')",
                "DELETE FROM session_message WHERE id = 'm02'",
            ],
        ),
        (
            "old.sql",
            "ses_1",
            [
                "UPDATE session SET title = 'x' WHERE id = 'ses_1'",
                "UPDATE session SET revert = '{\"messageID\":\"msg_5\"}' WHERE id = 'ses_1'",
                "UPDATE message SET data = '{}', time_updated = 1777622600000 WHERE id = 'msg_6'",
                "INSERT INTO part VALUES ('prt_15', 'msg_6', 'ses_1', 1, 1, '{}')",
                "DELETE FROM part WHERE id = 'prt_01'",
            ],
        ),
    ] {
        let home = Home::new();
        let agent = home.database(DATABASE, &sample(AGENT, file));
        // Another chat that stays as it is.
        for table in ["session_v2", "session_message", "session", "message"] {
            let copy = format!(
                "CREATE TEMP TABLE copy AS SELECT * FROM {table} WHERE id IN ('s1', 'm02', 'ses_1', 'msg_1');
                 UPDATE copy SET id = 'other';"
            );
            if agent.execute_batch(&copy).is_ok() {
                if table.contains("message") {
                    agent
                        .execute_batch("UPDATE copy SET session_id = 'other';")
                        .unwrap();
                }
                agent
                    .execute_batch(&format!(
                        "INSERT INTO {table} SELECT * FROM copy; DROP TABLE copy;"
                    ))
                    .unwrap();
            }
        }
        let mut last = stamps(&home);
        assert_eq!(last.len(), 2, "{last:?}");
        assert_eq!(stamps(&home), last);
        for change in changes {
            agent.execute_batch(change).unwrap();
            let now = stamps(&home);
            assert_ne!(now[session], last[session], "{change}");
            assert_eq!(now["other"], last["other"], "{change}");
            last = now;
        }
    }
}

#[test]
fn the_database_can_be_elsewhere() {
    let sql = sample(AGENT, "old.sql");
    let mut home = Home::new();
    let folder = home.moved("XDG_DATA_HOME", "daten");
    let _first = home.database(folder.join("opencode/opencode.db"), &sql);
    let _second = home.database(
        folder.join("opencode/opencode-next.db"),
        &sample(AGENT, "new.sql"),
    );
    assert_eq!(home.sessions(AGENT), ["s1", "ses_1"]);

    let other = folder.join("opencode/mine/other.db");
    let _third = home.database(&other, &sql.replace("ses_", "own_"));
    for (path, sessions) in [
        ("mine/other.db", vec!["own_1"]),
        (other.to_str().unwrap(), vec!["own_1"]),
        ("gone.db", vec![]),
        (":memory:", vec![]),
    ] {
        let vars = &mut home.machine.vars;
        vars.insert("OPENCODE_DB".to_string(), path.to_string());
        assert_eq!(home.sessions(AGENT), sessions, "{path}");
    }
}

#[test]
fn an_unknown_database_is_reported() {
    let home = Home::new();
    let agent = home.database(DATABASE, "");
    assert!(home.list(AGENT).is_empty());
    agent.execute_batch("CREATE TABLE something(id);").unwrap();
    let error = reader(AGENT).list(&home.machine).unwrap_err();
    assert!(matches!(error, AgentError::Unknown { .. }), "{error}");

    // One chat that is gone since it was listed.
    let home = Home::new();
    let agent = home.database(DATABASE, &sample(AGENT, "new.sql"));
    let chat = &home.list(AGENT)[0];
    agent.execute_batch("DELETE FROM session_v2;").unwrap();
    let error = home.read(AGENT, chat).unwrap_err();
    assert!(matches!(error, AgentError::Changed(_)), "{error}");
}
