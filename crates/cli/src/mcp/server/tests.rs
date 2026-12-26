//! Conversations with the server, with pretend tools that can be slow or break.

use std::slice;
use std::sync::Mutex;
use std::thread::JoinHandle;

use super::*;
use crate::mcp::message::BROKEN;

const PATIENCE: Duration = Duration::from_secs(20);

/// Every call says what happened, and waits if its text says so.
struct Pretend {
    calls: Mutex<Vec<String>>,
    folders: Mutex<Vec<PathBuf>>,
    /// A tool that waits goes on when something comes from here.
    go_on: Mutex<Receiver<()>>,
}

impl Tools for Pretend {
    fn call(&self, tool: &str, params: Value) -> Answer<String> {
        let text = params["text"].as_str().unwrap_or_default().to_owned();
        self.calls.lock().unwrap().push(format!("{tool} {text}"));
        match text.as_str() {
            "wait" => {
                self.go_on.lock().unwrap().recv_timeout(PATIENCE).unwrap();
                Ok("waited".into())
            }
            "panic" => panic!("on purpose"),
            "error" => Err(ApiError::new(Code::NotFound, "It is not there.").hint("Look again.")),
            "plain error" => Err(ApiError::new(Code::NotFound, "It is not there.")),
            _ => Ok(format!("{tool} did {params}")),
        }
    }

    fn set_folder(&self, folder: PathBuf) {
        self.folders.lock().unwrap().push(folder);
    }
}

/// What is written goes to the test, one message at a time.
struct Wire(Vec<u8>, Sender<Value>);

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.extend_from_slice(bytes);
        while let Some(end) = self.0.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.0.drain(..=end).collect();
            let gone = |_| io::Error::from(io::ErrorKind::BrokenPipe);
            let message = serde_json::from_slice(&line).expect("every line is JSON");
            self.1.send(message).map_err(gone)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Agent {
    input: Option<io::PipeWriter>,
    output: Receiver<Value>,
    go_on: Sender<()>,
    tools: Arc<Pretend>,
    server: Option<JoinHandle<()>>,
}

impl Agent {
    fn new(knows_folder: bool) -> Self {
        let (from_agent, input) = io::pipe().unwrap();
        let (sender, output) = mpsc::channel();
        let (go_on, gate) = mpsc::channel();
        let tools = Arc::new(Pretend {
            calls: Mutex::default(),
            folders: Mutex::default(),
            go_on: Mutex::new(gate),
        });
        let served = tools.clone();
        let server = thread::spawn(move || {
            serve(from_agent, Wire(Vec::new(), sender), served, knows_folder);
        });
        Self {
            input: Some(input),
            output,
            go_on,
            tools,
            server: Some(server),
        }
    }

    /// Has already said hello in this version.
    fn with_version(version: &str) -> Self {
        let mut agent = Self::new(true);
        let answer = agent.initialize(version, json!({}));
        assert_eq!(answer["result"]["protocolVersion"], version);
        agent
    }

    fn write(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.write_all(b"\n").unwrap();
    }

    fn send(&mut self, message: Value) {
        self.write(&message.to_string());
    }

    fn read(&self) -> Value {
        self.output.recv_timeout(PATIENCE).expect("an answer")
    }

    fn ask(&mut self, message: Value) -> Value {
        self.send(message);
        self.read()
    }

    fn initialize(&mut self, version: &str, capabilities: Value) -> Value {
        self.ask(json!({
            "jsonrpc": "2.0", "id": "hello", "method": "initialize",
            "params": {
                "protocolVersion": version,
                "capabilities": capabilities,
                "clientInfo": {"name": "test", "version": "1"},
            },
        }))
    }

    fn call(&mut self, id: impl Into<Value>, text: &str) {
        self.send(call(id, text));
    }

    /// Everything before this has been read, and nothing else was answered.
    fn nothing_more(&mut self) {
        let answer = self.ask(json!({"jsonrpc": "2.0", "id": "quiet?", "method": "ping"}));
        assert_eq!(answer["id"], "quiet?", "{answer}");
    }

    /// Closes the input and returns what still comes.
    fn end(mut self) -> Vec<Value> {
        self.input = None;
        let rest = self.output.iter().collect();
        self.server.take().unwrap().join().unwrap();
        rest
    }
}

fn call(id: impl Into<Value>, text: &str) -> Value {
    let params = json!({"name": "remember", "arguments": {"text": text}});
    json!({"jsonrpc": "2.0", "id": id.into(), "method": "tools/call", "params": params})
}

/// The same request, the way a client without `initialize` sends it.
fn stateless(mut message: Value) -> Value {
    if message.get("params").is_none() {
        message["params"] = json!({});
    }
    message["params"]["_meta"] = json!({VERSION: STATELESS, CAPABILITIES: {}});
    message
}

fn text(answer: &Value) -> &str {
    answer["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn a_normal_conversation() {
    for version in WITH_HANDSHAKE {
        let mut agent = Agent::new(true);
        let hello = agent.initialize(version, json!({"roots": {}}));
        let result = &hello["result"];
        assert_eq!(hello["id"], "hello");
        assert_eq!(result["protocolVersion"], version);
        assert_eq!(result["capabilities"], json!({"tools": {}}));
        assert_eq!(result["serverInfo"]["name"], "mytopus");
        assert!(result["instructions"].as_str().unwrap().len() > 100);
        assert!(result.get("resultType").is_none());
        agent.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

        let list = agent.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 10);
        assert!(list["result"].get("ttlMs").is_none());

        agent.call(2, "x");
        let answer = agent.read();
        assert_eq!(answer["id"], 2);
        assert_eq!(answer["result"]["isError"], false);
        assert_eq!(answer["result"]["content"][0]["type"], "text");
        assert_eq!(text(&answer), r#"remember did {"text":"x"}"#);
        assert_eq!(agent.end(), Vec::<Value>::new());
    }
}

#[test]
fn an_unknown_version_gets_our_newest_one() {
    for asked in [STATELESS, "2024-10-07", "2099-01-01", ""] {
        let mut agent = Agent::new(true);
        let hello = agent.initialize(asked, json!({}));
        assert_eq!(hello["result"]["protocolVersion"], "2025-11-25", "{asked}");
    }
    let mut agent = Agent::new(true);
    let hello = agent.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}));
    assert_eq!(hello["error"]["code"], WRONG_PARAMS);
}

#[test]
fn it_also_works_without_a_beginning() {
    let mut agent = Agent::new(true);
    let discover = json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover"});
    let answer = agent.ask(stateless(discover));
    let result = &answer["result"];
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["supportedVersions"][0], STATELESS);
    assert_eq!(result["supportedVersions"].as_array().unwrap().len(), 5);
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["_meta"][SERVER]["name"], "mytopus");
    assert!(result["ttlMs"].is_u64() && result["cacheScope"] == "public");
    assert!(result["instructions"].is_string());

    let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    let answer = agent.ask(stateless(list));
    let result = &answer["result"];
    assert_eq!(result["tools"].as_array().unwrap().len(), 10);
    assert_eq!(result["resultType"], "complete");
    assert!(result["ttlMs"].is_u64() && result["cacheScope"] == "public");

    let answer = agent.ask(stateless(call("x", "hi")));
    assert_eq!(answer["id"], "x");
    assert_eq!(answer["result"]["resultType"], "complete");
    assert_eq!(answer["result"]["_meta"][SERVER]["name"], "mytopus");
    assert_eq!(text(&answer), r#"remember did {"text":"hi"}"#);

    // These are gone in this version.
    for method in ["ping", "logging/setLevel", "resources/list"] {
        let gone = json!({"jsonrpc": "2.0", "id": 3, "method": method});
        let answer = agent.ask(stateless(gone));
        assert_eq!(answer["error"]["code"], UNKNOWN_METHOD, "{method}");
    }
}

#[test]
fn both_ways_side_by_side() {
    let mut agent = Agent::with_version("2025-06-18");
    let answer = agent.ask(stateless(call(1, "a")));
    assert_eq!(answer["result"]["resultType"], "complete");
    let answer = agent.ask(call(2, "b"));
    assert!(answer["result"].get("resultType").is_none());
    // Some clients name the version they agreed on in every message.
    let mut named = call(3, "c");
    named["params"]["_meta"] = json!({VERSION: "2025-06-18", "progressToken": 1});
    let answer = agent.ask(named);
    assert!(answer["result"].get("resultType").is_none());
}

#[test]
fn a_request_without_a_version_is_refused() {
    let mut agent = Agent::new(true);
    let code = |answer: Value| answer["error"]["code"].as_i64().unwrap();
    // Nobody has said hello.
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    assert_eq!(code(agent.ask(list.clone())), WRONG_PARAMS);
    assert_eq!(code(agent.ask(call(1, "x"))), WRONG_PARAMS);

    let mut without_capabilities = stateless(list.clone());
    without_capabilities["params"]["_meta"] = json!({VERSION: STATELESS});
    assert_eq!(code(agent.ask(without_capabilities)), WRONG_PARAMS);
    let mut number = stateless(list.clone());
    number["params"]["_meta"][VERSION] = json!(20_260_728);
    assert_eq!(code(agent.ask(number)), WRONG_PARAMS);

    let mut other = stateless(list);
    other["params"]["_meta"][VERSION] = json!("2099-01-01");
    let answer = agent.ask(other);
    assert_eq!(answer["error"]["code"], OTHER_VERSION);
    assert_eq!(answer["error"]["data"]["requested"], "2099-01-01");
    assert_eq!(answer["error"]["data"]["supported"][0], STATELESS);
    // A ping is always fine.
    agent.nothing_more();
    assert!(agent.tools.calls.lock().unwrap().is_empty());
}

#[test]
fn the_tools_say_what_they_do() {
    let tools: Vec<Value> = Session::tools().into_iter().map(describe).collect();
    let with = |hint: &str| -> Vec<&str> {
        let tools = tools.iter().filter(|t| t["annotations"][hint] == true);
        tools.map(|tool| tool["name"].as_str().unwrap()).collect()
    };
    // If one of them gets a new name, the hints have to be looked at again.
    assert_eq!(with("destructiveHint"), ["forget"]);
    assert_eq!(with("openWorldHint"), Vec::<&str>::new());
    let reading = ["start", "recall", "tasks", "chats", "chat"];
    assert_eq!(with("readOnlyHint"), reading);
    let repeatable = [
        "start", "recall", "remember", "forget", "tasks", "chats", "chat",
    ];
    assert_eq!(with("idempotentHint"), repeatable);
    for tool in &tools {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert_eq!(tool["title"], tool["annotations"]["title"]);
        assert!(tool["title"].is_string() && tool["description"].is_string());
    }
}

#[test]
fn errors_of_tools_are_results() {
    let mut agent = Agent::with_version("2025-11-25");
    let answer = agent.ask(call(1, "error"));
    assert_eq!(answer["result"]["isError"], true);
    assert_eq!(text(&answer), "It is not there.\nLook again.");
    let answer = agent.ask(call(2, "plain error"));
    assert_eq!(text(&answer), "It is not there.");
    // Also a mistake of ours, and the next call works again.
    let answer = agent.ask(call(3, "panic"));
    assert_eq!(answer["result"]["isError"], true);
    assert!(text(&answer).contains("Something went wrong"), "{answer}");
    assert_eq!(agent.ask(call(4, "x"))["result"]["isError"], false);
}

#[test]
fn wrong_requests_get_an_explanation() {
    let mut agent = Agent::with_version("2025-11-25");
    let request = |method: &str, params: Value| json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    for (request, code) in [
        (request("tools/call", json!({})), WRONG_PARAMS),
        (request("tools/call", json!({"name": 5})), WRONG_PARAMS),
        (request("tools/call", json!({"name": "rm"})), WRONG_PARAMS),
        (
            request("tools/call", json!({"name": "recall", "arguments": [1]})),
            WRONG_PARAMS,
        ),
        (request("tools/list", json!({"cursor": "x"})), WRONG_PARAMS),
        (request("tools/list", json!([])), WRONG_PARAMS),
        (request("resources/list", json!({})), UNKNOWN_METHOD),
        (request("server/discover", json!({})), UNKNOWN_METHOD),
        (request("", json!({})), UNKNOWN_METHOD),
    ] {
        let answer = agent.ask(request.clone());
        assert_eq!(answer["error"]["code"], code, "{request}");
        assert_eq!(answer["id"], 1);
    }
    // What we repeat stays short.
    let long = "é".repeat(100_000);
    let answer = agent.ask(request(&long, json!({})));
    assert!(answer.to_string().len() < 500);
    let answer = agent.ask(request("tools/call", json!({"name": long})));
    assert!(answer.to_string().len() < 500);
    // Missing arguments are no arguments.
    for arguments in [
        json!({"name": "tasks"}),
        json!({"name": "tasks", "arguments": null}),
    ] {
        let answer = agent.ask(request("tools/call", arguments));
        assert_eq!(text(&answer), "tasks did {}");
    }
    assert_eq!(agent.tools.calls.lock().unwrap().len(), 2);
}

#[test]
fn broken_lines_change_nothing() {
    let mut agent = Agent::with_version("2025-11-25");
    for (line, code) in [
        ("{", BROKEN),
        ("nonsense", BROKEN),
        ("5", NOT_A_MESSAGE),
        ("{}", NOT_A_MESSAGE),
        ("[]", NOT_A_MESSAGE),
        (
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#,
            NOT_A_MESSAGE,
        ),
    ] {
        agent.write(line);
        let answer = agent.read();
        assert_eq!(answer["error"]["code"], code, "{line}");
        assert_eq!(answer.get("id"), Some(&Value::Null));
    }
    // Empty lines are nothing at all.
    agent.write("");
    agent.write("  \r");
    agent.nothing_more();
}

#[test]
fn notifications_are_never_answered() {
    let mut agent = Agent::with_version("2025-11-25");
    for method in ["tools/list", "tools/call", "initialize", "ping", "nonsense"] {
        agent.send(json!({"jsonrpc": "2.0", "method": method}));
    }
    for params in [
        json!({}),
        json!({"requestId": 77}),
        json!({"requestId": {}}),
    ] {
        let method = "notifications/cancelled";
        agent.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }
    // Also answers that nobody asked for.
    agent.send(json!({"jsonrpc": "2.0", "id": 1, "result": {"roots": [{"uri": "file:///C:/x"}]}}));
    agent.send(json!({"jsonrpc": "2.0", "id": "folder-0", "result": {"roots": []}}));
    agent.send(json!({"jsonrpc": "2.0", "id": 1, "error": {"code": 1, "message": "no"}}));
    agent.nothing_more();
    assert!(agent.tools.calls.lock().unwrap().is_empty());
    assert!(agent.tools.folders.lock().unwrap().is_empty());
}

#[test]
fn a_slow_tool_does_not_block_the_rest() {
    let mut agent = Agent::with_version("2025-11-25");
    agent.call(1, "wait");
    agent.call(2, "x");
    agent.nothing_more();
    let list = agent.ask(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}));
    assert_eq!(list["id"], 3);
    agent.go_on.send(()).unwrap();
    // The tools work one after the other.
    assert_eq!(agent.read()["id"], 1);
    assert_eq!(agent.read()["id"], 2);
}

#[test]
fn cancelled_requests_get_no_answer() {
    let mut agent = Agent::with_version("2025-11-25");
    let cancel = |id: Value| json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id, "reason": "changed"}});
    agent.call(1, "wait");
    agent.call("two", "never");
    agent.call(3, "x");
    agent.send(cancel(json!(1)));
    agent.send(cancel(json!("two")));
    // An id of another type is another id.
    agent.send(cancel(json!("3")));
    agent.nothing_more();
    agent.go_on.send(()).unwrap();
    assert_eq!(agent.read()["id"], 3);
    agent.nothing_more();
    let calls = agent.tools.calls.lock().unwrap().clone();
    assert_eq!(calls, ["remember wait", "remember x"]);
}

#[test]
fn batches_in_the_versions_that_have_them() {
    for version in WITH_BATCHES {
        let mut agent = Agent::with_version(version);
        let ping = |id: i64| json!({"jsonrpc": "2.0", "id": id, "method": "ping"});
        let note = json!({"jsonrpc": "2.0", "method": "notifications/x"});
        agent.send(json!([
            ping(1),
            call(2, "wait"),
            note,
            5,
            call(3, "x"),
            call(4, "y")
        ]));
        // Other requests don't wait for it.
        agent.nothing_more();
        let method = "notifications/cancelled";
        let params = json!({"requestId": 3});
        agent.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
        agent.nothing_more();
        agent.go_on.send(()).unwrap();
        let answers = agent.read();
        let ids: Vec<&Value> = answers
            .as_array()
            .unwrap()
            .iter()
            .map(|a| &a["id"])
            .collect();
        assert_eq!(ids, [&json!(1), &Value::Null, &json!(2), &json!(4)]);
        assert_eq!(answers[1]["error"]["code"], NOT_A_MESSAGE);

        // Without a request there is no answer, not even an empty one.
        agent.send(json!([note, note]));
        agent.nothing_more();
        for wrong in [json!([]), Value::Array(vec![ping(1); MAX_BATCH + 1])] {
            assert_eq!(agent.ask(wrong)["error"]["code"], NOT_A_MESSAGE);
        }
        let full = agent.ask(Value::Array(vec![ping(1); MAX_BATCH]));
        assert_eq!(full.as_array().unwrap().len(), MAX_BATCH);
    }
}

#[test]
fn too_many_requests_do_not_pile_up() {
    let mut agent = Agent::with_version("2025-11-25");
    agent.call(0, "wait");
    // One more than there is room for, because the first one is already running.
    for id in 1..=MAX_WAITING + 1 {
        agent.call(id, "x");
    }
    let answer = agent.read();
    assert_eq!(answer["id"], MAX_WAITING + 1);
    assert_eq!(answer["result"]["isError"], true);
    assert!(text(&answer).contains("Too many requests"), "{answer}");
    agent.go_on.send(()).unwrap();
    for id in 0..=MAX_WAITING {
        assert_eq!(agent.read()["id"], id);
    }

    // The same for a few that need much memory, and afterwards there is room again.
    let mut big = call(0, "x");
    big["params"]["arguments"]["list"] = Value::Array(vec![json!(0); 200_000]);
    let fitting = MAX_WEIGHT / message::weight(big.to_string().as_bytes());
    assert!((2..10).contains(&fitting));
    for _ in 0..2 {
        agent.call("slow", "wait");
        for id in 0..=fitting {
            big["id"] = json!(id);
            agent.send(big.clone());
        }
        assert_eq!(agent.read()["id"], fitting);
        agent.go_on.send(()).unwrap();
        assert_eq!(agent.read()["id"], "slow");
        for id in 0..fitting {
            assert_eq!(agent.read()["id"], id);
        }
    }
}

#[test]
fn a_line_that_is_too_long_is_refused() {
    let mut agent = Agent::with_version("2025-11-25");
    agent.call(1, &"x".repeat(MAX_LINE));
    let answer = agent.read();
    assert_eq!(answer["error"]["code"], NOT_A_MESSAGE);
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("8 MiB")
    );
    agent.nothing_more();
    assert!(agent.tools.calls.lock().unwrap().is_empty());
}

#[test]
fn at_the_end_the_running_tool_is_finished() {
    let mut agent = Agent::with_version("2025-11-25");
    agent.call(1, "wait");
    agent.call(2, "x");
    agent.nothing_more();
    let go_on = agent.go_on.clone();
    let tools = agent.tools.clone();
    let waiter = thread::spawn(move || {
        // Longer than the time in which something new may begin.
        thread::sleep(TIME_TO_BEGIN + Duration::from_millis(300));
        go_on.send(()).unwrap();
    });
    let rest = agent.end();
    waiter.join().unwrap();
    assert_eq!(rest.len(), 1, "{rest:?}");
    assert_eq!((&rest[0]["id"], text(&rest[0])), (&json!(1), "waited"));
    assert_eq!(*tools.calls.lock().unwrap(), ["remember wait"]);
}

#[test]
fn what_was_sent_right_before_the_end_is_answered() {
    let mut agent = Agent::with_version("2025-11-25");
    for id in 0..20 {
        agent.call(id, "x");
    }
    // The last line has no line end.
    let last = call(20, "x").to_string();
    agent
        .input
        .as_mut()
        .unwrap()
        .write_all(last.as_bytes())
        .unwrap();
    let start = Instant::now();
    assert_eq!(agent.end().len(), 21);
    assert!(start.elapsed() < Duration::from_secs(5));

    // Half a message is refused, and then it is over.
    let mut agent = Agent::with_version("2025-11-25");
    agent
        .input
        .as_mut()
        .unwrap()
        .write_all(b"{\"jsonrpc\":")
        .unwrap();
    let rest = agent.end();
    assert_eq!((rest.len(), &rest[0]["error"]["code"]), (1, &json!(BROKEN)));
    assert_eq!(Agent::new(true).end(), Vec::<Value>::new());
}

#[test]
fn it_ends_when_nobody_reads() {
    let mut agent = Agent::with_version("2025-11-25");
    let (_, nothing) = mpsc::channel();
    agent.output = nothing;
    agent.send(json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}));
    // The input is still open.
    agent.server.take().unwrap().join().unwrap();
}

/// A folder as an address and as a path.
fn folder(name: &str) -> (String, PathBuf) {
    if cfg!(windows) {
        let address = format!("file:///c%3A/my%20work/{name}");
        (address, format!(r"c:\my work\{name}").into())
    } else {
        let address = format!("file:///my%20work/{name}");
        (address, format!("/my work/{name}").into())
    }
}

#[test]
fn the_agent_is_asked_for_its_folder() {
    let mut agent = Agent::new(false);
    agent.initialize("2025-06-18", json!({"roots": {"listChanged": true}}));
    // Only after it is ready.
    agent.nothing_more();
    agent.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let first = agent.read();
    assert_eq!(first["method"], "roots/list");
    agent.send(json!({"jsonrpc": "2.0", "method": "notifications/roots/list_changed"}));
    let second = agent.read();
    assert_ne!(first["id"], second["id"]);

    let (a, path_a) = folder("a");
    let (b, path_b) = folder("b");
    let answer = |id: &Value, uris: &[&str]| {
        let roots: Vec<Value> = uris.iter().map(|uri| json!({"uri": uri})).collect();
        json!({"jsonrpc": "2.0", "id": id, "result": {"roots": roots}})
    };
    // The answer to the first question is too old by now.
    agent.send(answer(&first["id"], &[&a]));
    agent.nothing_more();
    assert!(agent.tools.folders.lock().unwrap().is_empty());
    agent.send(answer(&second["id"], &["https://example.com", "x", &b, &a]));
    agent.nothing_more();
    assert_eq!(
        *agent.tools.folders.lock().unwrap(),
        slice::from_ref(&path_b)
    );

    // The same folder again, none at all or nonsense: nothing changes.
    for result in [
        answer(&second["id"], &[&b]),
        answer(&second["id"], &[]),
        json!({"jsonrpc": "2.0", "id": second["id"], "result": {"roots": 5}}),
        json!({"jsonrpc": "2.0", "id": second["id"], "result": {"roots": [5, {"uri": 5}]}}),
        json!({"jsonrpc": "2.0", "id": second["id"], "error": {"code": 1, "message": ""}}),
    ] {
        agent.send(result);
    }
    agent.nothing_more();
    assert_eq!(agent.tools.folders.lock().unwrap().len(), 1);
    agent.send(answer(&second["id"], &[&a]));
    agent.nothing_more();
    assert_eq!(*agent.tools.folders.lock().unwrap(), [path_b, path_a]);
}

#[test]
fn nobody_is_asked_without_need() {
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    // The folder is known, or the agent has no list of folders.
    for (knows_folder, capabilities) in [
        (true, json!({"roots": {}})),
        (false, json!({})),
        (false, json!({"roots": null})),
        (false, json!([])),
    ] {
        let mut agent = Agent::new(knows_folder);
        agent.initialize("2025-11-25", capabilities);
        agent.send(ready.clone());
        agent.nothing_more();
    }
    // Clients without `initialize` must never be asked anything.
    let mut agent = Agent::new(false);
    agent.send(ready);
    agent.nothing_more();
}

#[test]
fn the_folder_that_the_model_names_is_better() {
    let mut agent = Agent::new(false);
    agent.initialize("2025-06-18", json!({"roots": {}}));
    agent.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let question = agent.read();
    let params = json!({"name": "start", "arguments": {"folder": "/x"}});
    agent.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params}));
    let answer = |uri: &str| {
        let roots = json!({"roots": [{"uri": uri}]});
        json!({"jsonrpc": "2.0", "id": question["id"], "result": roots})
    };
    agent.send(answer(&folder("a").0));
    agent.nothing_more();
    assert!(agent.tools.folders.lock().unwrap().is_empty());
    // But when the agent moves on to another folder, that counts.
    agent.send(answer(&folder("b").0));
    agent.nothing_more();
    assert_eq!(*agent.tools.folders.lock().unwrap(), [folder("b").1]);
}

#[test]
fn subscriptions_end_with_the_server() {
    let mut agent = Agent::new(true);
    let listen = |id: Value| {
        let params = json!({"notifications": {"toolsListChanged": true}});
        let method = "subscriptions/listen";
        stateless(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
    };
    for id in ["a", "b"] {
        let answer = agent.ask(listen(json!(id)));
        let method = "notifications/subscriptions/acknowledged";
        assert_eq!(answer["method"], method);
        assert!(answer.get("id").is_none());
        assert_eq!(answer["params"]["_meta"][SUBSCRIPTION], id);
        assert_eq!(answer["params"]["notifications"], json!({}));
    }
    let method = "notifications/cancelled";
    let params = json!({"requestId": "a"});
    agent.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    let rest = agent.end();
    assert_eq!(rest.len(), 1, "{rest:?}");
    assert_eq!(rest[0]["id"], "b");
    assert_eq!(rest[0]["result"]["resultType"], "complete");
    assert_eq!(rest[0]["result"]["_meta"][SUBSCRIPTION], "b");
}

#[test]
fn there_is_a_limit_for_subscriptions() {
    let mut agent = Agent::new(true);
    let method = "subscriptions/listen";
    for id in 0..=MAX_SUBSCRIPTIONS {
        let listen = json!({"jsonrpc": "2.0", "id": id, "method": method});
        let answer = agent.ask(stateless(listen));
        assert_eq!(answer.get("error").is_some(), id == MAX_SUBSCRIPTIONS);
    }
    assert_eq!(agent.end().len(), MAX_SUBSCRIPTIONS);
}
