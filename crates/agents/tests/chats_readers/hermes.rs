use mytopus_agents::Os;

use crate::support::{Home, assert_nothing_hidden, facts, said, sample};

const AGENT: &str = "hermes";
const DATABASE: &str = ".hermes/state.db";

#[test]
fn a_chat_in_the_newest_format() {
    let home = Home::new();
    let _agent = home.database(DATABASE, &sample(AGENT, "new.sql"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "20260501_080000_ab12");
    assert_eq!(
        facts(&chat),
        [
            "Rosen im Mai",
            "/home/sara/Garten",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:00:15Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: When do I cut roses? 🌹",
            "assistant: I will look it up.",
            "web_search: Input:\nquery: cut roses\n\nOutput:\nin March",
            "assistant: In March, before they grow.",
            "user: Only the red ones",
            "assistant: حسنًا، الحمراء فقط.",
            "user: [picture]",
            "user: Is this one red?",
        ]
    );
}

#[test]
fn a_chat_that_went_on_in_a_second_session() {
    let home = Home::new();
    let agent = home.database(DATABASE, &sample(AGENT, "old.sql"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "a1");
    assert_eq!(
        facts(&chat),
        [
            "Moving house #2",
            "-",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:01:52Z"
        ]
    );
    let whole = [
        "user: We move in June 📦",
        "terminal: Input:\ncommand: cal 6\n\nOutput:\nJune 2026",
        "assistant: June has four weekends.",
        "user: yes",
        "assistant: Which one?",
        "user: السبت الأول",
        "assistant: Shall I order boxes?",
        "user: yes",
    ];
    assert_eq!(said(&chat), whole);

    // Damaged: the first session goes on with the second one, and the other way round.
    agent
        .execute_batch(
            "UPDATE sessions SET parent_session_id = 'a2' WHERE id = 'a1';
             UPDATE sessions SET ended_at = 1, end_reason = 'compression' WHERE id = 'a2';",
        )
        .unwrap();
    assert!(home.list(AGENT).is_empty());
    assert_eq!(
        said(&home.read(AGENT, &reference(&home, "a1")).unwrap()),
        whole
    );
}

fn reference(home: &Home, session: &str) -> mytopus_agents::ChatRef {
    mytopus_agents::ChatRef {
        session: session.to_string(),
        path: home.path(DATABASE),
        stamp: String::new(),
    }
}

#[test]
fn only_chats_of_the_person_are_listed() {
    let home = Home::new();
    let agent = home.database(DATABASE, &sample(AGENT, "old.sql"));
    let add = |id: &str, source: &str, parent: &str, config: &str, started: u32| {
        agent
            .execute(
                "INSERT INTO sessions(id, source, parent_session_id, model_config, started_at)
                 VALUES (?1, ?2, nullif(?3, ''), ?4, 1777622400 + ?5)",
                rusqlite::params![id, source, parent, config, started],
            )
            .unwrap();
        agent
            .execute(
                "INSERT INTO messages(session_id, role, content, timestamp) VALUES (?1, 'user', 'x', 1)",
                [id],
            )
            .unwrap();
    };
    add("phone", "whatsapp", "", "", 0);
    for source in ["subagent", "tool", "kanban", "oneshot", "cron", "webhook"] {
        add(source, source, "", "", 0);
    }
    add("branch", "cli", "phone", r#"{"_branched_from":"phone"}"#, 0);
    add("reset", "cli", "phone", r#"{"_reset_from":"phone"}"#, 0);
    add("helper 2", "cli", "phone", "damaged {", 0);
    add("helper 3", "cli", "a1", r#"{"_delegate_from":"a1"}"#, 200);
    add("orphan", "cli", "gone", "", 0);
    agent
        .execute_batch(
            "UPDATE sessions SET ended_at = 1777622500, end_reason = 'branched' WHERE id = 'reset';
             INSERT INTO sessions(id, source, started_at) VALUES ('unused', 'cli', 1);",
        )
        .unwrap();
    add("old branch", "cli", "reset", "", 150);
    add("old helper", "cli", "reset", "", 50);
    assert_eq!(
        home.sessions(AGENT),
        ["a1", "branch", "old branch", "phone", "reset"]
    );
}

#[test]
fn every_profile_has_a_database() {
    let sql = sample(AGENT, "old.sql");
    let mut home = Home::on(Os::Windows);
    let renamed = |name: &str| sql.replace("'a1'", &format!("'{name}'"));
    let _agents = [
        home.database("AppData/Local/hermes/state.db", &renamed("main")),
        home.database(
            "AppData/Local/hermes/profiles/work/state.db",
            &renamed("work"),
        ),
        home.database("AppData/Local/hermes/profiles/empty/state.db", ""),
        home.database(".hermes/state.db", &renamed("before")),
        // A copy of a chat in another profile.
        home.database(".hermes/profiles/copy/state.db", &renamed("main")),
    ];
    home.write(
        "AppData/Local/hermes/profiles/damaged/state.db",
        "no database",
    );
    assert_eq!(home.sessions(AGENT), ["before", "main", "work"]);
    for chat in home.list(AGENT) {
        assert_eq!(said(&home.read(AGENT, &chat).unwrap()).len(), 8);
    }

    let folder = home.moved("HERMES_HOME", "elsewhere");
    assert!(home.list(AGENT).is_empty());
    let _other = home.database(folder.join("state.db"), &renamed("moved"));
    assert_eq!(home.sessions(AGENT), ["moved"]);
}

#[test]
fn every_change_of_a_chat_changes_its_stamp() {
    let id = "20260501_080000_ab12";
    for (file, session, changes) in [
        (
            "new.sql",
            id,
            vec![
                "UPDATE sessions SET title = 'x' WHERE id = '20260501_080000_ab12'",
                "UPDATE messages SET active = 0; UPDATE sessions SET transcript_revision = 13",
            ],
        ),
        (
            "old.sql",
            "a1",
            vec![
                "UPDATE sessions SET title = 'x' WHERE id = 'a2'",
                "INSERT INTO messages(session_id, role, content, timestamp) VALUES ('a2', 'user', 'x', 5)",
                "DELETE FROM messages WHERE id = 2",
                "ALTER TABLE messages ADD COLUMN active INTEGER NOT NULL DEFAULT 1",
                "UPDATE messages SET active = 0 WHERE id = 3",
            ],
        ),
    ] {
        let home = Home::new();
        let agent = home.database(DATABASE, &sample(AGENT, file));
        let stamp = || {
            let chats = home.list(AGENT);
            chats
                .into_iter()
                .find(|chat| chat.session == session)
                .unwrap()
                .stamp
        };
        let mut last = stamp();
        assert_eq!(stamp(), last);
        for change in changes {
            agent.execute_batch(change).unwrap();
            let now = stamp();
            assert_ne!(now, last, "{change}");
            last = now;
        }
    }
}
