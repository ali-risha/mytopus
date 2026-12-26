//! `mytopus mcp`, started and used in the way agents do it.

mod common;

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use common::{AGENT, Computer, Running, ask, call, request, stateless};
use serde_json::{Value, json};

/// The id in an answer such as `Saved as [0a1b2c3d].`
fn id_in(text: &str) -> String {
    let id = text
        .strip_prefix("Saved as [")
        .and_then(|rest| rest.strip_suffix("]."));
    id.unwrap_or_else(|| panic!("it was not saved: {text}"))
        .to_owned()
}

/// The titles of everything that is saved, as the person sees them.
fn titles(pc: &Computer) -> Vec<String> {
    let items = ask(&pc.app(), "items.list", json!({"limit": 200}));
    let items = items["items"].as_array().unwrap().iter();
    let mut titles: Vec<String> = items
        .map(|item| item["title"].as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    titles
}

fn use_every_tool(server: &mut Running) {
    let start = server.done("start", json!({}));
    assert!(start.contains("Answer in German."), "{start}");
    let saved = server.done(
        "remember",
        json!({"title": "Coffee ☕", "text": "No sugar, *ever*."}),
    );
    let id = id_in(&saved);
    let found = server.done("recall", json!({"query": "sugar"}));
    assert!(
        found.contains("Coffee ☕") && found.contains(&id),
        "{found}"
    );
    let forgotten = server.done("forget", json!({"ids": [id]}));
    assert!(!forgotten.is_empty());
    let found = server.done("recall", json!({"query": "sugar"}));
    assert!(!found.contains("Coffee"), "{found}");

    let skill = "---\nname: tidy\ndescription: Tidy up.\n---\nDo it.";
    server.done(
        "propose",
        json!({"kind": "skill", "title": "tidy", "text": skill}),
    );
    server.done("task", json!({"title": "Water the plants"}));
    assert!(server.done("tasks", json!({})).contains("Water the plants"));
    let handoff = json!({"goal": "A garden", "done": "The plan.", "next": "Dig."});
    server.done("handoff", handoff);
    assert!(server.done("start", json!({})).contains("Dig."));
    server.done("chats", json!({}));

    // A wrong use is explained to the model, and is no error of the protocol.
    for (tool, arguments, words) in [
        ("chat", json!({"id": "missing"}), "chat"),
        ("recall", json!({"querry": "x"}), "querry"),
        ("remember", json!({"title": "x"}), "text"),
        ("forget", json!({"ids": "all"}), "parameters"),
    ] {
        let (text, is_error) = server.call(tool, arguments);
        assert!(is_error && text.contains(words), "{tool}: {text}");
    }
}

#[test]
fn an_agent_uses_every_tool() {
    let pc = Computer::ready();
    pc.save("instruction", "Language", "Answer in German.");
    let mut server = pc.server(AGENT);
    let hello = server.hello(json!({}));
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(hello["result"]["serverInfo"]["name"], "mytopus");
    let list = server.ask(&request(1, "tools/list", json!({})));
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    let expected = [
        "start", "recall", "remember", "forget", "propose", "tasks", "task", "handoff", "chats",
        "chat",
    ];
    assert_eq!(names, expected);
    for tool in tools {
        let notes = &tool["annotations"];
        assert_eq!(notes["destructiveHint"], tool["name"] == "forget", "{tool}");
        assert_eq!(notes["openWorldHint"], false, "{tool}");
        assert!(notes["readOnlyHint"].is_boolean(), "{tool}");
        assert!(!tool["title"].as_str().unwrap().is_empty(), "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
    use_every_tool(&mut server);
    let end = server.end();
    assert_eq!((end.code, end.output.len()), (Some(0), 0), "{end:?}");
    assert_eq!(end.errors, "");
}

#[test]
fn the_newest_version_needs_no_beginning() {
    let pc = Computer::ready();
    let mut server = pc.server(AGENT);
    let found = server.ask(&stateless(request(1, "server/discover", json!({}))));
    assert_eq!(found["result"]["supportedVersions"][0], "2026-07-28");
    let list = server.ask(&stateless(request(2, "tools/list", json!({}))));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 10);
    let fact = json!({"title": "Tea", "text": "With milk."});
    let saved = server.ask(&stateless(call(3, "remember", fact)));
    assert_eq!(saved["result"]["isError"], false, "{saved}");
    assert_eq!(saved["result"]["resultType"], "complete");
    let found = server.ask(&stateless(call(4, "recall", json!({"query": "milk"}))));
    assert!(found.to_string().contains("Tea"), "{found}");
    assert_eq!(server.end().code, Some(0));
}

/// Without a brain or a connection there is still a server, because an agent only says "failed"
/// about one that does not start.
#[test]
fn whoever_can_not_use_it_yet_learns_why() {
    let empty = Computer::new();
    let ready = Computer::ready();
    for (pc, agent, words) in [
        (&empty, AGENT, "Set up Mytopus in the app first"),
        (&ready, "claude-code", "not connected"),
        (&ready, "nobody", "not connected"),
        (&ready, "../../x", "not connected"),
        (&ready, "", "not connected"),
    ] {
        let mut server = pc.server(agent);
        server.hello(json!({}));
        let list = server.ask(&request(1, "tools/list", json!({})));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 10);
        for (tool, arguments) in [
            ("start", json!({})),
            ("recall", json!({})),
            ("remember", json!({"title": "x", "text": "y"})),
        ] {
            let (text, is_error) = server.call(tool, arguments);
            assert!(is_error && text.contains(words), "{agent}: {text}");
        }
        let end = server.end();
        assert_eq!((end.code, end.errors.as_str()), (Some(0), ""), "{agent}");
    }
    assert!(titles(&ready).is_empty());
    assert!(
        !empty.path("user/Mytopus").exists(),
        "it makes no brain on its own"
    );
}

/// The address of a folder, as agents write it.
fn address(path: &Path) -> String {
    let path = path.to_str().unwrap().replace('\\', "/");
    let encoded = path.bytes().map(|byte| match byte {
        b'/' | b'.' | b'-' | b'_' => char::from(byte).to_string(),
        _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    });
    let encoded: String = encoded.collect();
    format!("file:///{}", encoded.trim_start_matches('/'))
}

#[test]
fn the_folder_decides_which_things_belong_to_the_work() {
    let pc = Computer::ready();
    let code = pc.path("user/My Code/größe");
    fs::create_dir_all(code.join("src")).unwrap();
    let work = json!({"title": "Work", "folders": [code], "agents": [AGENT]});
    ask(&pc.app(), "areas.save", work);
    let is_work = |server: &mut Running| {
        let start = server.done("start", json!({}));
        start.starts_with("This work belongs to the area work")
    };

    let mut server = pc.server(AGENT);
    server.hello(json!({}));
    assert!(
        !is_work(&mut server),
        "it was started in the folder of the person"
    );

    // The folder in which the agent starts it.
    let mut command = pc.program(&["mcp", "--agent", AGENT]);
    command.current_dir(&code);
    let mut server = Running::new(command);
    server.hello(json!({}));
    assert!(is_work(&mut server));

    // A folder that somebody has chosen, also one that depends on the current one.
    for folder in [code.join("src").to_str().unwrap(), "My Code/größe"] {
        let args = ["mcp", "--agent", AGENT, "--folder", folder];
        let mut server = Running::new(pc.program(&args));
        // Then nobody is asked.
        server.hello(json!({"roots": {"listChanged": true}}));
        assert!(is_work(&mut server), "{folder}");
    }

    // The folders that the agent has open.
    let mut server = pc.server(AGENT);
    server.hello(json!({"roots": {"listChanged": true}}));
    let open = |server: &mut Running, path: &Path| {
        let question = server.read();
        assert_eq!(question["method"], "roots/list", "{question}");
        let roots = json!({"roots": [{"uri": address(path), "name": "x"}]});
        server.send(&json!({"jsonrpc": "2.0", "id": question["id"], "result": roots}));
    };
    open(&mut server, &code.join("src"));
    assert!(is_work(&mut server));
    let changed = json!({"jsonrpc": "2.0", "method": "notifications/roots/list_changed"});
    server.send(&changed);
    open(&mut server, &pc.path("user"));
    assert!(!is_work(&mut server));
}

#[test]
fn two_servers_on_one_brain_lose_nothing() {
    const EACH: usize = 100;
    let pc = Computer::ready();
    thread::scope(|scope| {
        for name in ["one", "two"] {
            let mut server = pc.server(AGENT);
            scope.spawn(move || {
                server.hello(json!({}));
                for number in 0..EACH {
                    let title = format!("Fact {name} {number}");
                    let fact = json!({"title": title, "text": format!("Text of {title}.")});
                    let id = id_in(&server.done("remember", fact));
                    let found = server.done("recall", json!({"id": id}));
                    assert!(found.contains(&format!("Text of {title}.")), "{found}");
                }
                assert_eq!(server.end().code, Some(0));
            });
        }
    });
    let mut expected = Vec::new();
    for number in 0..EACH {
        expected.extend(["one", "two"].map(|name| format!("Fact {name} {number}")));
    }
    expected.sort();
    assert_eq!(titles(&pc), expected);
}

#[test]
fn nonsense_does_not_stop_it() {
    let pc = Computer::ready();
    let mut server = pc.server(AGENT);
    server.hello(json!({}));
    let refused = |server: &mut Running, bytes: &[u8], code: i64| {
        server.write(bytes);
        server.write(b"\n");
        let answer = server.read();
        assert_eq!(answer["error"]["code"], code, "{answer}");
        let still_there = server.ask(&request("ping", "ping", json!({})));
        assert_eq!(still_there["result"], json!({}));
    };
    let garbage: Vec<u8> = (0..=255_u8).filter(|byte| *byte != b'\n').collect();
    refused(&mut server, &garbage, -32700);
    refused(&mut server, &[0; 1000], -32700);
    refused(&mut server, b"\xff\xfe{\x00}\x00", -32700);
    refused(&mut server, b"{\"jsonrpc\":\"2.0\",\"id\":1,", -32700);
    refused(&mut server, "[".repeat(100_000).as_bytes(), -32700);
    refused(&mut server, r#"{"a":"#.repeat(50_000).as_bytes(), -32700);
    // More than a line may have, and nothing of it is kept.
    refused(&mut server, &vec![b'x'; 9 << 20], -32600);
    refused(&mut server, b"[]", -32600);
    refused(
        &mut server,
        br#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#,
        -32600,
    );
    refused(
        &mut server,
        br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":[]}"#,
        -32602,
    );
    refused(
        &mut server,
        br#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#,
        -32602,
    );
    refused(
        &mut server,
        br#"{"jsonrpc":"2.0","id":1,"method":"rm -rf"}"#,
        -32601,
    );
    // Nobody waits for these.
    server.write(b"\n\r\n   \n");
    server.write(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/what\"}\n");
    server.write(b"{\"jsonrpc\":\"2.0\",\"id\":99,\"result\":{}}\n");
    // The end comes in the middle of a message, and half a wish is no wish.
    let half = call(5, "remember", json!({"title": "Half", "text": "x"})).to_string();
    server.write(half[..half.len() - 2].as_bytes());
    let end = server.end();
    assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
    let last: Vec<Value> = end
        .output
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(last.len(), 1, "{last:?}");
    assert_eq!(last[0]["error"]["code"], -32700);
    assert!(titles(&pc).is_empty());
}

#[test]
fn it_ends_together_with_the_agent() {
    let pc = Computer::ready();
    // Even if nobody has ever said anything.
    let end = pc.server(AGENT).end();
    assert_eq!((end.code, end.output.len()), (Some(0), 0));
    assert!(end.time < Duration::from_secs(1), "{:?}", end.time);

    // What was sent before is still done, also without a line break at the end.
    let mut server = pc.server(AGENT);
    server.hello(json!({}));
    let last = call(1, "remember", json!({"title": "Last", "text": "Words."}));
    server.write(last.to_string().as_bytes());
    let end = server.end();
    assert_eq!(end.code, Some(0));
    assert!(end.time < Duration::from_secs(2), "{:?}", end.time);
    assert_eq!(end.output.len(), 1);
    assert!(end.output[0].contains("\"isError\":false"), "{end:?}");
    assert_eq!(titles(&pc), ["Last"]);
}

/// Some agents don't wait for our end. What they got an answer for has to be there anyway.
#[test]
fn a_sudden_end_harms_nothing() {
    let pc = Computer::ready();
    let mut saved = Vec::new();
    let fact = |title: &str| json!({"title": title, "text": format!("About {title}.")});
    for round in 0..10 {
        let mut server = pc.server(AGENT);
        server.hello(json!({}));
        for number in 0..5 {
            let title = format!("Fact {round} {number}");
            id_in(&server.done("remember", fact(&title)));
            saved.push(title);
        }
        // This one is in the middle of its work.
        let open = fact(&format!("Open end {round}"));
        server.send(&call(1, "remember", open));
        thread::sleep(Duration::from_millis(3 * round));
        server.kill();
    }
    let titles = titles(&pc);
    for title in &saved {
        assert!(titles.contains(title), "{title} is missing");
    }
    let mut server = pc.server(AGENT);
    server.hello(json!({}));
    id_in(&server.done("remember", fact("Afterwards")));
}

#[test]
fn everybody_sees_the_changes_of_the_others() {
    let pc = Computer::ready();
    let mut server = pc.server(AGENT);
    server.hello(json!({}));
    assert!(!server.done("recall", json!({})).contains("Train"));
    pc.save("fact", "Train", "It leaves at nine.");
    assert!(
        server
            .done("recall", json!({"query": "train"}))
            .contains("at nine")
    );
    // As soon as the person disconnects the agent, it sees nothing any more.
    ask(&pc.app(), "agents.forget", json!({"id": AGENT}));
    let (text, is_error) = server.call("recall", json!({"query": "train"}));
    assert!(is_error && !text.contains("nine"), "{text}");
}
