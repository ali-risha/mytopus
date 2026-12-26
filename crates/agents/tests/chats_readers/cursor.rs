use std::collections::BTreeMap;

use mytopus_agents::{AgentError, Os};
use proptest::prelude::{Strategy, any, prop, prop_oneof};
use rusqlite::Connection;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::support::{Home, assert_nothing_hidden, check, facts, reader, said, sample};

const AGENT: &str = "cursor";
const LARGE: &str = ".config/Cursor/User/globalStorage/state.vscdb";
const HOST: &str = ".grok/agent-host-daemon";
const A: &str = "0a0a0a0a-1111-4222-8333-444455556666";
const B: &str = "0b0b0b0b-1111-4222-8333-444455556666";

/// The tables of the newest app and of the command line.
const APP: &str = "CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);";
const COMMAND_LINE: &str = "CREATE TABLE blobs (id TEXT PRIMARY KEY, data BLOB);
                            CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);";

/// The stamp of each chat.
fn stamps(home: &Home) -> BTreeMap<String, String> {
    let chats = home.list(AGENT).into_iter();
    chats.map(|chat| (chat.session, chat.stamp)).collect()
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value > 0x7F {
        bytes.push(value as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}

/// A field with a number, in the format Protocol Buffers.
fn number(field: u64, value: u64) -> Vec<u8> {
    [varint(field << 3), varint(value)].concat()
}

/// A field with a text or with a message.
fn bytes(field: u64, value: impl AsRef<[u8]>) -> Vec<u8> {
    let value = value.as_ref();
    let length = varint(value.len() as u64);
    [varint(field << 3 | 2), length, value.to_vec()].concat()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The database of one chat.
struct Pieces {
    database: Connection,
    is_app: bool,
}

impl Pieces {
    fn put(&self, key: &str, value: &[u8]) {
        let table = if self.is_app { "cursorDiskKV" } else { "blobs" };
        self.database
            .execute(
                &format!("INSERT OR REPLACE INTO {table} VALUES (?1, ?2)"),
                rusqlite::params![key, value],
            )
            .unwrap();
    }

    /// Stores a piece and returns its name.
    fn add(&self, data: impl AsRef<[u8]>) -> Vec<u8> {
        let name = Sha256::digest(&data).to_vec();
        let prefix = if self.is_app { "agentKv:blob:" } else { "" };
        self.put(&format!("{prefix}{}", hex(&name)), data.as_ref());
        name
    }

    /// Stores a turn: what the person wrote and what the assistant did.
    fn turn(&self, message: &[u8], steps: &[Vec<u8>]) -> Vec<u8> {
        let mut turn = bytes(1, self.add(message));
        for step in steps {
            turn.extend(bytes(2, self.add(step)));
        }
        turn.extend(bytes(17, number(3, 1_777_622_401_000)));
        self.add(bytes(1, turn))
    }

    /// Stores one turn with these uses of tools, and returns the root.
    fn root_with(&self, calls: &[Vec<u8>]) -> Vec<u8> {
        let steps: Vec<Vec<u8>> = calls.iter().map(|call| bytes(2, call)).collect();
        self.add(bytes(8, self.turn(&bytes(1, "go"), &steps)))
    }

    /// Stores the facts of the command line about the chat.
    fn facts(&self, facts: &serde_json::Value) {
        let facts = hex(facts.to_string().as_bytes());
        self.database
            .execute("INSERT OR REPLACE INTO meta VALUES ('0', ?1)", [facts])
            .unwrap();
    }
}

fn app_chat(home: &Home, store: &str, session: &str) -> Pieces {
    let path = format!("{store}/sessions/{session}/session.sqlite");
    Pieces {
        database: home.database(path, APP),
        is_app: true,
    }
}

fn app_facts(home: &Home, store: &str, session: &str, root: &[u8]) {
    let facts = json!({
        "sessionId": session,
        "title": "Wale im Norden",
        "workspacePaths": ["/home/sara/Norden"],
        "createdAtMs": 1_777_622_400_000_i64,
        "latestRootBlobIdHex": hex(root),
    });
    home.write(
        &format!("{store}/sessions/{session}/meta.json"),
        facts.to_string(),
    );
}

fn command_line_chat(home: &Home, folder: &str, session: &str) -> Pieces {
    let path = format!("{folder}/chats/{}/{session}/store.db", "0f".repeat(16));
    Pieces {
        database: home.database(path, COMMAND_LINE),
        is_app: false,
    }
}

/// Some turns with everything that can be in them, except for the many kinds of tools.
fn turns(pieces: &Pieces) -> Vec<Vec<u8>> {
    let time = |field, second: u64| number(field, 1_777_622_400_000 + second * 1_000);
    let answer = |text: &str, second| bytes(1, [bytes(1, text), time(2, second)].concat());
    let shell = [
        bytes(1, bytes(1, "sail --north")),
        bytes(2, bytes(1, bytes(5, "3 whales"))),
    ];
    let shell = [
        bytes(1, shell.concat()),
        bytes(57, "t1"),
        time(59, 4),
        time(60, 5),
    ];
    let long_step = pieces.add(bytes(2, shell.concat()));
    let long_text = pieces.add("Is it a long way? 🧭");
    let first = [
        bytes(1, "Where can we see whales? 🐋"),
        bytes(2, "id"),
        bytes(3, bytes(4, bytes(1, "INJECTED"))),
        time(25, 2),
    ];
    let pushed = [bytes(1, "PROGRAM: go on"), number(5, 1)];
    let picture = [bytes(3, bytes(1, "SECRET")), time(25, 8)];
    let command = pieces.add(bytes(1, "date"));
    let output = pieces.add([bytes(1, "Fri May 1"), number(3, 0)].concat());
    vec![
        pieces.turn(
            &first.concat(),
            &[
                bytes(3, bytes(1, "HIDDEN")),
                answer("<think>HIDDEN</think>I will look it up.", 3),
                bytes(2, bytes(34, bytes(1, long_step))),
            ],
        ),
        pieces.turn(&pushed.concat(), &[answer("In Andenes. في أندينيس", 6)]),
        pieces.add(bytes(2, [bytes(1, command), bytes(2, output)].concat())),
        pieces.turn(&picture.concat(), &[answer("That is a sperm whale.", 9)]),
        pieces.turn(&bytes(18, long_text), &[]),
    ]
}

const SAID: [&str; 8] = [
    "user: Where can we see whales? 🐋",
    "assistant: I will look it up.",
    "Shell: Input:\ncommand: sail --north\n\nOutput:\n3 whales",
    "assistant: In Andenes. في أندينيس",
    "shell: Input:\ncommand: date\n\nOutput:\nFri May 1",
    "user: [picture]",
    "assistant: That is a sperm whale.",
    "user: Is it a long way? 🧭",
];

/// The chat in the newest app.
fn write_app_chat(home: &Home) {
    let pieces = app_chat(home, HOST, A);
    let turns = turns(&pieces);
    let undone = pieces.turn(&bytes(1, "UNDONE"), &[]);
    // The names of all turns but the last are in rows of their own.
    for (row, name) in turns.iter().take(4).chain([&undone]).enumerate() {
        let row = format!("agentHost:turns:{:012}", row + 7);
        pieces.put(&row, &[&name[..], b"more"].concat());
    }
    let header = json!({"v": 1, "turns": [7, 11], "lastTurn": hex(&turns[4])}).to_string();
    let length = u32::try_from(header.len()).unwrap().to_le_bytes();
    let state = bytes(9, "file:///elsewhere");
    let root = pieces.add([&length[..], header.as_bytes(), &state].concat());
    app_facts(home, HOST, A, &root);
}

/// The chat in the command line. Returns the facts about it, too.
fn write_command_line_chat(home: &Home) -> (Pieces, serde_json::Value) {
    let pieces = command_line_chat(home, ".cursor", B);
    let mut root = bytes(1, pieces.add(r#"{"role":"system","content":"INJECTED"}"#));
    for turn in turns(&pieces) {
        root.extend(bytes(8, turn));
    }
    root.extend(bytes(9, "file:///home/sara/Fahrpl%C3%A4ne"));
    let facts = json!({
        "agentId": B,
        "name": "New Agent",
        "createdAt": 1_777_622_400_000_i64,
        "latestRootBlobId": hex(&pieces.add(root)),
        "blobEncryptionKey": "SECRET",
    });
    pieces.facts(&facts);
    (pieces, facts)
}

/// Both, after the programs were closed.
pub fn write_small_databases(home: &Home) {
    write_app_chat(home);
    write_command_line_chat(home);
}

#[test]
fn a_chat_in_the_newest_app() {
    let home = Home::new();
    write_app_chat(&home);
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, A);
    assert_eq!(
        facts(&chat),
        [
            "Wale im Norden",
            "/home/sara/Norden",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:00:09Z"
        ]
    );
    assert_eq!(said(&chat), SAID);
}

#[test]
fn a_chat_of_the_command_line() {
    let home = Home::new();
    let (pieces, mut facts_of_chat) = write_command_line_chat(&home);
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(facts(&chat)[..2], ["-", "/home/sara/Fahrpläne"]);
    assert_eq!(said(&chat), SAID);

    facts_of_chat["name"] = json!("Whales");
    pieces.facts(&facts_of_chat);
    assert_eq!(home.read_one(AGENT).title.as_deref(), Some("Whales"));
    // The newer versions have this file, too.
    home.write(
        &format!(".cursor/chats/{}/{B}/meta.json", "0f".repeat(16)),
        r#"{"title":"Wale","createdAtMs":1777622300000,"updatedAtMs":1777622600000}"#,
    );
    assert_eq!(home.read_one(AGENT).title.as_deref(), Some("Wale"));
}

#[test]
fn an_old_chat_of_the_command_line() {
    let home = Home::new();
    let pieces = command_line_chat(&home, ".cursor", A);
    let message = |role: &str, content: serde_json::Value, more: serde_json::Value| {
        let message =
            json!({"role": role, "content": content, "providerOptions": {"cursor": more}});
        pieces.add(message.to_string())
    };
    let call = |id: &str, name: &str, args: serde_json::Value| json!({"type": "tool-call", "toolCallId": id, "toolName": name, "args": args});
    let result = |id: &str, result: &str| json!([{"type": "tool-result", "toolCallId": id, "toolName": "x", "result": result}]);
    let failed = json!({"highLevelToolCallResult": {"isError": true}});
    let names = [
        message("system", json!("INJECTED"), json!({})),
        message("user", json!("<user_info>INJECTED</user_info>"), json!({})),
        message(
            "user",
            json!([{"type": "text", "text": "<user_query>\nHow deep is the sea? 🌊\n</user_query>"}]),
            json!({}),
        ),
        message(
            "assistant",
            json!([
                {"type": "reasoning", "text": "HIDDEN", "signature": "SECRET"},
                {"type": "text", "text": "One moment."},
                call("a", "Read", json!({"path": "sea.txt"})),
                call("b", "Shell", json!({"command": "depth"})),
            ]),
            json!({}),
        ),
        message("tool", result("b", "depth is unknown"), failed),
        message("tool", result("a", "11 km"), json!({})),
        message("assistant", json!("Eleven kilometres. ١١ كم"), json!({})),
        message(
            "user",
            json!("<user_query>INJECTED: a summary</user_query>"),
            json!({"isSummary": true}),
        ),
    ];
    let said_there = [
        "user: How deep is the sea? 🌊",
        "assistant: One moment.",
        "Read: Input:\npath: sea.txt\n\nOutput:\n11 km",
        "Shell: Input:\ncommand: depth\n\nError:\ndepth is unknown",
        "assistant: Eleven kilometres. ١١ كم",
    ];
    // Without a root that can be read, the messages count in the order in which they were stored.
    for root in [
        None,
        Some("00".repeat(32)),
        Some(hex(&pieces.add([0xFF; 50]))),
    ] {
        pieces.facts(&json!({"name": "Meer", "latestRootBlobId": root}));
        let chat = home.read_one(AGENT);
        assert_nothing_hidden(&chat);
        assert_eq!(said(&chat), said_there, "{root:?}");
    }

    // With a root, only the messages in it count, in its order.
    message("user", json!("<user_query>UNDONE</user_query>"), json!({}));
    let thanks = message("user", json!("<user_query>شكرا</user_query>"), json!({}));
    let names = [&[thanks], &names[..]].concat();
    let root = names.iter().flat_map(|name| bytes(1, name));
    let root = pieces.add(root.collect::<Vec<u8>>());
    pieces.facts(&json!({"name": "Meer", "latestRootBlobId": hex(&root)}));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.title.as_deref(), Some("Meer"));
    assert_eq!(said(&chat)[0], "user: شكرا");
    assert_eq!(said(&chat)[1..], said_there);
}

#[test]
fn chats_that_were_only_just_created() {
    let home = Home::new();
    let app = app_chat(&home, HOST, A);
    let command_line = command_line_chat(&home, ".cursor", B);
    assert_eq!(home.sessions(AGENT), [A, B]);
    let read = |home: &Home| {
        let chats = home.list(AGENT).into_iter();
        let chats = chats.map(|chat| home.read(AGENT, &chat).map(|chat| chat.messages.len()));
        chats.map(Result::ok).collect::<Vec<_>>()
    };
    assert_eq!(read(&home), [Some(0), Some(0)]);
    app_facts(&home, HOST, A, &app.add(""));
    command_line.facts(&json!({"latestRootBlobId": ""}));
    assert_eq!(read(&home), [Some(0), Some(0)]);
    // A root that is not there.
    app_facts(&home, HOST, A, &[7; 32]);
    command_line.facts(&json!({"latestRootBlobId": hex(&[7; 32])}));
    assert_eq!(read(&home), [None, None]);
}

#[test]
fn missing_parts_are_mentioned() {
    let home = Home::new();
    let pieces = app_chat(&home, HOST, A);
    let note = "mytopus: Mytopus could not find a part of this chat.";
    let read = |root: Vec<u8>| {
        app_facts(&home, HOST, A, &pieces.add(root));
        said(&home.read_one(AGENT))
    };
    let gone = bytes(8, [7; 32]);
    assert_eq!(read(gone.clone()), [note]);
    let turn = |message: Vec<u8>, answer: &str| {
        let step = pieces.add(bytes(1, bytes(1, answer)));
        let turn = [bytes(1, message), bytes(2, step)].concat();
        bytes(8, pieces.add(bytes(1, turn)))
    };
    let whole = turn(pieces.add(bytes(1, "one")), "two");
    let without_question = turn(vec![7; 32], "three");
    assert_eq!(
        read([gone.clone(), gone, whole, without_question].concat()),
        [
            note,
            "user: one",
            "assistant: two",
            note,
            "assistant: three"
        ]
    );
}

#[test]
fn what_tools_got_and_returned() {
    let home = Home::new();
    let pieces = app_chat(&home, HOST, A);
    let content = pieces.add("line one\nline two");
    let value = |kind, value: &str| bytes(2, bytes(kind, value));
    let pair = |name: &str, value: Vec<u8>| bytes(2, [bytes(1, name), value].concat());
    let list = bytes(
        6,
        [bytes(1, bytes(3, "a")), bytes(1, number(4, 1))].concat(),
    );
    let double = [vec![2 << 3 | 1], 2.5_f64.to_le_bytes().to_vec()].concat();
    let whole = [vec![2 << 3 | 1], 40_f64.to_le_bytes().to_vec()].concat();
    let object = bytes(5, bytes(1, [bytes(1, "deep"), value(3, "x")].concat()));
    let other_program = [
        bytes(1, "sea-measure"),
        pair("depth", bytes(2, whole)),
        pair("width", bytes(2, double)),
        pair("names", bytes(2, list)),
        pair("more", bytes(2, object)),
        bytes(4, "sea"),
        bytes(5, "measure"),
    ]
    .concat();
    let option = |id: &str, text: &str| bytes(3, [bytes(1, id), bytes(2, text)].concat());
    let question = [
        bytes(1, "q1"),
        bytes(2, "Which boat?"),
        option("o1", "The red one"),
        option("o2", "The blue one"),
    ]
    .concat();
    let tree = [
        bytes(1, "/sea"),
        bytes(2, bytes(1, "/sea/north")),
        bytes(3, bytes(1, "map.txt")),
    ]
    .concat();
    let matches = [
        bytes(1, "map.txt"),
        bytes(2, [number(1, 5), bytes(2, "whale bay")].concat()),
    ]
    .concat();
    let entry = [bytes(1, "/sea"), bytes(2, bytes(3, bytes(1, matches)))].concat();
    let cases = [
        (
            1,
            [bytes(1, "sail"), bytes(2, "/sea"), number(3, 5)].concat(),
            [
                bytes(2, [bytes(1, "sail"), bytes(5, "a"), bytes(6, "b")].concat()),
                bytes(101, "x"),
            ]
            .concat(),
            "Shell: Input:\ncommand: sail\nfolder: /sea\n\nError:\na\nb",
        ),
        (
            1,
            bytes(1, "sail"),
            bytes(1, [bytes(5, ""), bytes(10, "both")].concat()),
            "Shell: Input:\ncommand: sail\n\nOutput:\nboth",
        ),
        (
            1,
            bytes(1, "sail"),
            bytes(4, [bytes(1, "sail"), bytes(3, "not now")].concat()),
            "Shell: Input:\ncommand: sail\n\nError:\nnot now",
        ),
        (1, bytes(1, "sail"), vec![], "Shell: Input:\ncommand: sail"),
        (
            3,
            bytes(1, "a.txt"),
            bytes(1, bytes(1, "a.txt")),
            "Delete: Input:\npath: a.txt",
        ),
        (
            4,
            [bytes(1, "/sea"), bytes(2, "*.txt")].concat(),
            bytes(1, [bytes(3, "a.txt"), bytes(3, "b.txt")].concat()),
            "Glob: Input:\nfolder: /sea\npattern: *.txt\n\nOutput:\na.txt\nb.txt",
        ),
        (
            5,
            bytes(1, "whale"),
            bytes(1, bytes(4, entry)),
            "Grep: Input:\npattern: whale\n\nOutput:\nmap.txt\nwhale bay",
        ),
        (
            8,
            bytes(1, "a.txt"),
            bytes(1, [bytes(7, "a.txt"), bytes(10, content)].concat()),
            "Read: Input:\npath: a.txt\n\nOutput:\nline one\nline two",
        ),
        (
            9,
            bytes(1, [bytes(1, "id"), bytes(2, "buy a map")].concat()),
            bytes(1, ""),
            "TodoWrite: Input:\ntodos: buy a map",
        ),
        (
            12,
            [bytes(1, "a.txt"), bytes(6, "new")].concat(),
            bytes(1, [bytes(5, "-old\n+new"), bytes(6, "SECRET")].concat()),
            "Edit: Input:\npath: a.txt\ncontent: new\n\nOutput:\n-old\n+new",
        ),
        (
            13,
            bytes(1, "/sea"),
            bytes(1, bytes(1, tree)),
            "LS: Input:\npath: /sea\n\nOutput:\n/sea/north\nmap.txt",
        ),
        (
            15,
            other_program.clone(),
            bytes(1, bytes(1, bytes(1, bytes(1, "11 km")))),
            "sea measure: Input:\ndepth: 40\nwidth: 2.5\nnames: [\"a\",true]\nmore: {\"deep\":\"x\"}\n\n\
             Output:\n11 km",
        ),
        (
            15,
            bytes(1, "sea-measure"),
            bytes(
                1,
                [bytes(1, bytes(1, bytes(1, "too deep"))), number(2, 1)].concat(),
            ),
            "sea-measure: Error:\ntoo deep",
        ),
        (
            19,
            [bytes(1, "Look"), bytes(2, "Look for whales")].concat(),
            bytes(1, bytes(1, bytes(1, bytes(1, "SUBAGENT")))),
            "Task: Input:\ndescription: Look\nprompt: Look for whales",
        ),
        (
            23,
            [bytes(1, "Boats"), bytes(2, question)].concat(),
            bytes(
                1,
                bytes(
                    1,
                    [bytes(1, "q1"), bytes(2, "o2"), bytes(2, "other")].concat(),
                ),
            ),
            "AskQuestion: Input:\ntitle: Boats\nquestions: Which boat?\nThe red one\nThe blue one\n\n\
             Output:\nThe blue one\nother",
        ),
        (
            24,
            bytes(1, "https://sea.example"),
            bytes(
                2,
                [bytes(1, "https://sea.example"), bytes(2, "no network")].concat(),
            ),
            "WebFetch: Input:\nurl: https://sea.example\n\nError:\nno network",
        ),
        // Close to hidden reasoning, so only the name is shown.
        (
            32,
            bytes(1, "HIDDEN"),
            bytes(1, bytes(1, "HIDDEN")),
            "Reflect: ",
        ),
        (4_000, bytes(1, "PROGRAM"), bytes(1, "PROGRAM"), "tool: "),
    ];
    let calls: Vec<Vec<u8>> = cases
        .iter()
        .map(|(tool, args, result, _)| {
            let result = match result.is_empty() {
                true => Vec::new(),
                false => bytes(2, result),
            };
            bytes(*tool, [bytes(1, args), result].concat())
        })
        .collect();
    app_facts(&home, HOST, A, &pieces.root_with(&calls));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    let said = said(&chat);
    assert_eq!(said.len(), cases.len() + 1);
    for ((.., expected), said) in cases.iter().zip(&said[1..]) {
        assert_eq!(said, expected);
    }
}

#[test]
fn a_chat_in_the_large_database() {
    let home = Home::new();
    let _agent = home.database(LARGE, &sample(AGENT, "new.sql"));
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, "c1");
    assert_eq!(
        facts(&chat),
        [
            "Wale im Norden",
            "/home/sara/Norden",
            "2026-05-01T08:00:01Z",
            "2026-05-01T08:00:12Z"
        ]
    );
    assert_eq!(
        said(&chat),
        [
            "user: Where can we see whales? 🐋",
            "assistant: I will look it up.",
            "web_search: Input:\nquery: whales in Norway\n\nOutput:\nAndenes, all year",
            "run_terminal_command_v2: Input:\ncommand: weather\n\nError:\nweather is unknown",
            "edit_file_v2: Input:\npath: plan.md\n\nError:\ncancelled",
            "user: [picture]",
            "assistant: Das ist ein Pottwal.",
            "user: شكرا",
            "read_file_v2: Input:\ntargetFile: plan.md",
        ]
    );
}

#[test]
fn chats_in_an_older_large_database() {
    let home = Home::on(Os::Windows);
    let _agent = home.database(
        "AppData/Roaming/Cursor/User/globalStorage/state.vscdb",
        &sample(AGENT, "old.sql"),
    );
    assert_eq!(home.sessions(AGENT), ["c1", "c2", "c5"]);
    let chats: Vec<_> = home
        .list(AGENT)
        .iter()
        .map(|chat| home.read(AGENT, chat).unwrap())
        .collect();
    chats.iter().for_each(assert_nothing_hidden);
    assert_eq!(
        facts(&chats[0]),
        [
            "Bücherregal",
            "/home/sara/Holz",
            "2025-05-01T08:00:01Z",
            "2025-05-01T08:00:02Z"
        ]
    );
    assert_eq!(
        said(&chats[0]),
        [
            "user: How many boards does the shelf need?",
            "assistant: Four boards. أربعة ألواح"
        ]
    );
    assert_eq!(
        facts(&chats[1]),
        ["Paint", "-", "2024-11-01T08:00:00Z", "-"]
    );
    assert_eq!(
        said(&chats[1]),
        [
            "user: Which colors do we have? 🎨",
            "assistant: I will look.",
            "read_file: Input:\npath: colors.txt\n\nOutput:\nblue, green",
            "assistant: Blue and green.",
        ]
    );
    assert_eq!(said(&chats[2]), ["user: first", "assistant: second"]);
}

#[test]
fn a_chat_in_a_text_file() {
    let home = Home::new();
    let folder = ".cursor/projects/home-sara/agent-transcripts";
    home.write(
        &format!("{folder}/{A}/{A}.jsonl"),
        sample(AGENT, "transcript.jsonl"),
    );
    // Older versions wrote these.
    home.write(
        &format!("{folder}/{B}.txt"),
        "user:\nhello\nassistant:\nyes",
    );
    let chat = home.read_one(AGENT);
    assert_nothing_hidden(&chat);
    assert_eq!(chat.session, A);
    assert_eq!(
        facts(&chat),
        ["-", "-", "2026-05-01T08:00:00Z", "2026-05-01T08:00:00Z"]
    );
    assert_eq!(
        said(&chat),
        [
            "user: Which bus goes to the sea? 🚌",
            "assistant: I will look.",
            "Read: Input:\npath: /home/sara/bus.txt",
            "Shell: Input:\ncommand: date",
            "assistant: Bus 12. الحافلة ١٢",
            "user: And back?",
        ]
    );
}

#[test]
fn a_chat_in_several_places_is_listed_once() {
    let home = Home::new();
    let text = |name: &str| {
        let query = r#"{"role":"user","message":{"content":"<user_query>text file</user_query>"}}"#;
        home.write(
            &format!(".cursor/projects/x/agent-transcripts/{name}.jsonl"),
            query,
        )
    };
    text(&format!("{A}/{A}"));
    text(B);
    assert_eq!(home.sessions(AGENT), [A, B]);

    let pieces = command_line_chat(&home, ".cursor", A);
    let root = bytes(8, pieces.turn(&bytes(1, "command line"), &[]));
    pieces.facts(&json!({"latestRootBlobId": hex(&pieces.add(root))}));
    let first = |home: &Home| said(&home.read(AGENT, &home.list(AGENT)[0]).unwrap());
    assert_eq!(home.sessions(AGENT), [A, B]);
    assert_eq!(first(&home), ["user: command line"]);

    let large = sample(AGENT, "new.sql").replace("c1", A);
    let _large = home.database(LARGE, &large);
    assert_eq!(home.sessions(AGENT), [A, B]);
    assert_eq!(first(&home).len(), 9);

    let pieces = app_chat(&home, HOST, A);
    let root = bytes(8, pieces.turn(&bytes(1, "newest app"), &[]));
    app_facts(&home, HOST, A, &pieces.add(root));
    assert_eq!(home.sessions(AGENT), [A, B]);
    assert_eq!(first(&home), ["user: newest app"]);
}

#[test]
fn copies_do_not_stand_in_for_a_busy_database() {
    let home = Home::new();
    drop(home.database(LARGE, &sample(AGENT, "new.sql")));
    for session in ["c1", "c2"] {
        let path = format!(".cursor/projects/x/agent-transcripts/{session}.jsonl");
        home.write(&path, sample(AGENT, "transcript.jsonl"));
    }
    assert_eq!(home.sessions(AGENT), ["c1"]);
    let change = home.start_change(LARGE);
    let error = reader(AGENT).list(&home.machine).unwrap_err();
    assert!(error.to_string().contains("busy"), "{error}");
    std::fs::remove_file(change).unwrap();
    // A damaged database stays damaged. Then a copy is better than nothing.
    home.write(LARGE, "damaged");
    assert_eq!(home.sessions(AGENT), ["c1", "c2"]);
}

#[test]
fn chats_of_subagents_are_hidden_in_all_places() {
    let home = Home::new();
    let folder = ".cursor/projects/x/agent-transcripts";
    let text = r#"{"role":"user","message":{"content":"<user_query>x</user_query>"}}"#;
    for name in ["main/main", "main/subagents/s1", "s1", "s2", "s3", "s4"] {
        home.write(&format!("{folder}/{name}.jsonl"), text);
    }
    home.write(&format!("{folder}/main/subagents/s2/s2.jsonl"), text);
    assert_eq!(home.sessions(AGENT), ["main", "s3", "s4"]);
    let _large = home.database(LARGE, &sample(AGENT, "new.sql").replace("c2", "s3"));
    assert_eq!(home.sessions(AGENT), ["c1", "main", "s4"]);

    let _host = home.database(
        format!("{HOST}/data.sqlite"),
        r#"CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
           INSERT INTO ItemTable VALUES
             ('agentHostDaemon:execConfig:main', '{"parent":{"parentSessionId":"main"}}'),
             ('agentHostDaemon:execConfig:c1', '{"parent":{"parentSessionId":""}}'),
             ('agentHostDaemon:execConfig:s3', 'damaged'),
             ('agentHostDaemon:execConfig:s4', '{"parent":{"parentSessionId":"c1"}}'),
             ('agentHostDaemon:other:main', '{"parent":{"parentSessionId":"c1"}}');"#,
    );
    let _chats = ["s4", "own"].map(|session| app_chat(&home, HOST, session));
    assert_eq!(home.sessions(AGENT), ["c1", "main", "own"]);
}

#[test]
fn every_change_of_a_chat_changes_its_stamp() {
    let home = Home::new();
    let agent = home.database(LARGE, &sample(AGENT, "old.sql"));
    let mut last = stamps(&home);
    assert_eq!(stamps(&home), last);
    for change in [
        "INSERT INTO cursorDiskKV VALUES ('bubbleId:c1:b3', '{}')",
        // The app always replaces a message as a whole.
        "INSERT INTO cursorDiskKV VALUES ('bubbleId:c1:b2', '{\"type\":2,\"text\":\"other\"}')",
        "INSERT INTO cursorDiskKV VALUES ('composerData:c1', '{\"composerId\":\"c1\"}')",
        "INSERT INTO ItemTable VALUES ('composer.composerHeaders',
         '{\"allComposers\":[{\"composerId\":\"c1\",\"name\":\"new\"}]}')",
        "DELETE FROM cursorDiskKV WHERE key = 'bubbleId:c1:b1'",
    ] {
        agent.execute_batch(change).unwrap();
        let now = stamps(&home);
        assert_ne!(now["c1"], last["c1"], "{change}");
        assert_eq!((&now["c2"], &now["c5"]), (&last["c2"], &last["c5"]));
        last = now;
    }

    let home = Home::new();
    let agent = home.database(LARGE, &sample(AGENT, "new.sql"));
    let pieces = app_chat(&home, HOST, A);
    let mut last = stamps(&home);
    agent
        .execute_batch("UPDATE composerHeaders SET lastUpdatedAt = 1 WHERE composerId = 'c1'")
        .unwrap();
    pieces.add("something new");
    for name in ["Wale im Norden", "Wale im Süden"] {
        let now = stamps(&home);
        assert_ne!(now["c1"], last["c1"]);
        assert_ne!(now[A], last[A]);
        last = now;
        app_facts(&home, HOST, A, name.as_bytes());
        agent
            .execute(
                "UPDATE composerHeaders SET value = ?1 WHERE composerId = 'c1'",
                [name],
            )
            .unwrap();
    }
}

#[test]
fn the_folders_can_be_elsewhere() {
    let mut home = Home::on(Os::Mac);
    let host = home.moved("GROK_HOME", "grok").join("agent-host-daemon");
    let host = host.to_str().unwrap();
    let _pieces = [
        app_chat(&home, host, "1"),
        app_chat(&home, &format!("{host}/backends/x"), "2"),
        app_chat(&home, &format!("{HOST}/hosts/y"), "3"),
        app_chat(&home, ".cursor-agents", "4"),
        app_chat(&home, ".molten-glass", "5"),
    ];
    let _large = home.database(
        "Library/Application Support/Cursor/User/globalStorage/state.vscdb",
        &sample(AGENT, "new.sql"),
    );
    let _others = ["CURSOR_DATA_DIR", "CURSOR_CONFIG_DIR", "XDG_CONFIG_HOME"].map(|variable| {
        let folder = home.moved(variable, variable);
        let folder = match variable {
            "XDG_CONFIG_HOME" => folder.join("cursor"),
            _ => folder,
        };
        command_line_chat(&home, folder.to_str().unwrap(), variable)
    });
    let _usual = command_line_chat(&home, ".cursor", "6");
    let sessions = home.sessions(AGENT);
    assert_eq!(
        sessions,
        [
            "1",
            "2",
            "3",
            "4",
            "5",
            "6",
            "CURSOR_CONFIG_DIR",
            "CURSOR_DATA_DIR",
            "XDG_CONFIG_HOME",
            "c1"
        ]
    );
    for chat in home.list(AGENT) {
        assert!(home.read(AGENT, &chat).is_ok(), "{chat:?}");
    }
}

#[test]
fn a_hostile_chat_has_an_end() {
    let home = Home::new();
    let pieces = app_chat(&home, HOST, A);
    // One large piece that is named again and again.
    let large = pieces.add(bytes(3, vec![b'x'; 60 * 1024 * 1024]));
    let answer = pieces.add(bytes(1, bytes(1, "again")));
    let steps = [bytes(2, answer), bytes(2, large)].concat();
    let turn = pieces.add(bytes(1, steps.repeat(1_000)));
    app_facts(&home, HOST, A, &pieces.add(bytes(8, turn).repeat(1_000)));
    let said = said(&home.read_one(AGENT));
    assert!((10..100).contains(&said.len()), "{}", said.len());
    assert_eq!(
        said.last().unwrap(),
        "mytopus: Mytopus left out the rest of this chat, because it is too large."
    );

    // More rows than anybody could ever read.
    let header = json!({"turns": [0, u64::MAX]}).to_string();
    let length = u32::try_from(header.len()).unwrap().to_le_bytes();
    let root = pieces.add([&length[..], header.as_bytes()].concat());
    app_facts(&home, HOST, A, &root);
    assert!(home.read_one(AGENT).messages.len() < 5);
}

/// A random message in the format Protocol Buffers, with fields that Cursor knows and others.
fn any_message() -> impl Strategy<Value = Vec<u8>> {
    let small = prop_oneof![
        (1..100_u64, any::<u64>()).prop_map(|(field, value)| number(field, value)),
        (1..100_u64, any::<String>()).prop_map(|(field, text)| bytes(field, text)),
        prop::collection::vec(any::<u8>(), 0..20),
    ];
    small.prop_recursive(6, 100, 8, |inner| {
        let fields = prop::collection::vec(inner, 0..8);
        (1..30_u64, fields).prop_map(|(field, fields)| bytes(field, fields.concat()))
    })
}

#[test]
fn random_tools_never_cause_a_crash() {
    let home = Home::new();
    let pieces = app_chat(&home, HOST, A);
    let calls = prop::collection::vec(any_message(), 1..20);
    check(200, calls, |calls| {
        app_facts(&home, HOST, A, &pieces.root_with(&calls));
        // Each one is shown, even if nobody knows what it was.
        assert_eq!(home.read_one(AGENT).messages.len(), calls.len() + 1);
    });

    // A list in a list in a list, and so on.
    let deep = (0..5_000).fold(bytes(3, "x"), |inner, _| bytes(6, bytes(1, inner)));
    let input = bytes(2, [bytes(1, "deep"), bytes(2, deep)].concat());
    let root = pieces.root_with(&[bytes(15, bytes(1, input))]);
    app_facts(&home, HOST, A, &root);
    let (open, close) = ("[".repeat(20), "]".repeat(20));
    assert_eq!(
        said(&home.read_one(AGENT))[1],
        format!("MCP: Input:\ndeep: {open}null{close}")
    );
}

#[test]
fn an_unknown_database_is_reported() {
    let home = Home::new();
    let agent = home.database(LARGE, "");
    assert!(home.list(AGENT).is_empty());
    agent
        .execute_batch("CREATE TABLE cursorDiskKV (key, value);")
        .unwrap();
    let error = reader(AGENT).list(&home.machine);
    assert!(matches!(error, Err(AgentError::Unknown { .. })));
}
