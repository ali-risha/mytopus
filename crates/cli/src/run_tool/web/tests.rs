//! Conversations between a pretend agent and a pretend server, with the bridge between them.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

use super::pretend::Request as Seen;
use super::pretend::{Pretend, Reply};
use super::*;
use crate::mcp::message::BROKEN;
use crate::mcp::server::{STATELESS, VERSION};

const PATIENCE: Duration = Duration::from_secs(20);

/// An invented login, put together here so that no scanner mistakes it for a real one.
fn login() -> String {
    format!("Bearer {}", "s3".repeat(12))
}

/// What is written goes to the test, one line at a time.
struct Wire(Vec<u8>, Sender<String>);

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.extend_from_slice(bytes);
        while let Some(end) = self.0.iter().position(|byte| *byte == b'\n') {
            let line = self.0.drain(..=end).collect();
            let line = String::from_utf8(line).unwrap();
            let _ = self.1.send(line.trim_end_matches('\n').to_owned());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Agent {
    input: Option<io::PipeWriter>,
    output: Receiver<String>,
    bridge: Option<JoinHandle<()>>,
}

impl Agent {
    fn new(web: &Pretend) -> Self {
        Self::with_address(&web.url)
    }

    fn with_address(url: &str) -> Self {
        let headers = BTreeMap::from([("Authorization".to_owned(), login())]);
        let server = Server::new("search", url, &headers, &[login()]).unwrap();
        let (from_agent, input) = io::pipe().unwrap();
        let (sender, output) = mpsc::channel();
        let bridge = Bridge::new(server, Box::new(Wire(Vec::new(), sender)));
        let bridge = Arc::new(bridge);
        Self {
            input: Some(input),
            output,
            bridge: Some(thread::spawn(move || bridge.serve(from_agent))),
        }
    }

    /// Has already begun a session.
    fn with_session(web: &Pretend) -> Self {
        let mut agent = Self::new(web);
        assert_eq!(
            agent.ask(&hello())["result"]["protocolVersion"],
            "2025-11-25"
        );
        agent.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        agent
    }

    fn write(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.write_all(b"\n").unwrap();
    }

    fn send(&mut self, message: &Value) {
        self.write(&message.to_string());
    }

    fn line(&self) -> String {
        self.output.recv_timeout(PATIENCE).expect("an answer")
    }

    fn read(&self) -> Value {
        serde_json::from_str(&self.line()).expect("every line is JSON")
    }

    fn ask(&mut self, message: &Value) -> Value {
        self.send(message);
        self.read()
    }

    /// Asks and returns the text of the error.
    fn fail(&mut self, message: &Value) -> String {
        let answer = self.ask(message);
        assert_eq!(answer["id"], message["id"], "{answer}");
        assert_eq!(answer["error"]["code"], INTERNAL, "{answer}");
        answer["error"]["message"].as_str().unwrap().to_owned()
    }

    /// Closes the input and returns what still comes.
    fn end(mut self) -> Vec<String> {
        self.input = None;
        self.bridge.take().unwrap().join().unwrap();
        self.output.try_iter().collect()
    }
}

fn hello() -> Value {
    json!({"jsonrpc": "2.0", "id": "hello", "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "test", "version": "1"},
    }})
}

fn call(id: impl Into<Value>, tool: &str) -> Value {
    let params = json!({"name": tool, "arguments": {}});
    json!({"jsonrpc": "2.0", "id": id.into(), "method": "tools/call", "params": params})
}

fn stateless(mut message: Value) -> Value {
    message["params"]["_meta"] = json!({VERSION: STATELESS});
    message
}

fn result(id: &Value, result: impl Into<Value>) -> Value {
    message::result(id, result.into())
}

/// Answers `initialize` and what belongs to it. Everything else is for the test.
fn with_session(
    answer: impl Fn(&Seen, &Value, &mut Reply) + Send + Sync + 'static,
) -> impl Fn(&Seen, &mut Reply) + Send + Sync + 'static {
    move |request, reply| {
        let message = request.message();
        match (request.method.as_str(), message["method"].as_str()) {
            ("POST", Some("initialize")) => {
                let hello = json!({"protocolVersion": "2025-11-25", "capabilities": {}});
                let session = [
                    ("Mcp-Session-Id", "session-1"),
                    ("Content-Type", "application/json"),
                ];
                reply.send(200, &session, &result(&message["id"], hello).to_string());
            }
            ("POST", Some("notifications/initialized")) => reply.send(202, &[], ""),
            ("GET", _) if request.header("last-event-id").is_empty() => reply.send(405, &[], ""),
            ("DELETE", _) => reply.send(200, &[], ""),
            _ => answer(request, &message, reply),
        }
    }
}

fn wait_until(what: impl Fn() -> bool) {
    let begin = Instant::now();
    while !what() {
        assert!(begin.elapsed() < PATIENCE, "it did not happen");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_session_from_the_beginning_to_the_end() {
    let web = Pretend::new(with_session(|_, message, reply| {
        let id = &message["id"];
        match message["method"].as_str() {
            Some("tools/list") => reply.json(&result(id, json!({"tools": []}))),
            _ => {
                reply.stream(&[]);
                let progress = json!({"progress": 1});
                let method = "notifications/progress";
                reply.message(&json!({"jsonrpc": "2.0", "method": method, "params": progress}));
                reply.event(": still here");
                reply.message(&result(id, "done"));
                reply.end();
            }
        }
    }));
    let mut agent = Agent::with_session(&web);
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    assert_eq!(agent.ask(&list), result(&json!(1), json!({"tools": []})));
    for id in 2..10 {
        agent.send(&call(id, "x"));
        assert_eq!(agent.read()["params"]["progress"], 1);
        assert_eq!(agent.read(), result(&json!(id), "done"));
    }
    wait_until(|| web.seen().iter().any(|request| request.method == "GET"));
    assert_eq!(agent.end(), Vec::<String>::new());

    let seen = web.seen();
    assert_eq!(
        seen.len(),
        1 + 1 + 1 + 8 + 1 + 1,
        "with the listener and the end"
    );
    for request in &seen {
        let what = format!("{} {}", request.method, request.body);
        let is_first = request.message()["method"] == "initialize";
        let (session, version) = if is_first {
            ("", "")
        } else {
            ("session-1", "2025-11-25")
        };
        assert_eq!(request.path, "/mcp");
        assert_eq!(request.header("authorization"), login(), "{what}");
        assert_eq!(request.header("mcp-session-id"), session, "{what}");
        assert_eq!(request.header("mcp-protocol-version"), version, "{what}");
        assert_eq!(request.header("mcp-method"), "", "{what}");
        if request.method == "POST" {
            assert_eq!(request.header("content-type"), "application/json");
            assert_eq!(
                request.header("accept"),
                "application/json, text/event-stream"
            );
        }
    }
    assert_eq!(seen.last().unwrap().method, "DELETE");
    // One for requests, one for what needs no answer, and one for the listener. On a busy
    // computer, one more can be needed before the first is free again.
    assert!((3..=4).contains(&web.connections()));
}

#[test]
fn without_a_session() {
    let web = Pretend::new(|request, reply| {
        let message = request.message();
        reply.json(&result(&message["id"], request.header("mcp-name")));
    });
    let mut agent = Agent::new(&web);
    let ask = |method: &str, params: Value| {
        stateless(json!({"jsonrpc": "2.0", "id": method, "method": method, "params": params}))
    };
    for (method, params, name) in [
        ("server/discover", json!({}), ""),
        ("tools/list", json!({"name": "no"}), ""),
        ("tools/call", json!({"name": "find"}), "find"),
        ("tools/call", json!({"name": "Zoë"}), "=?base64?Wm/Dqw==?="),
        ("prompts/get", json!({"name": "a b", "uri": "no"}), "a b"),
        (
            "resources/read",
            json!({"uri": "file:///x", "name": "no"}),
            "file:///x",
        ),
        ("tools/call", json!({"name": 5}), ""),
    ] {
        let answer = agent.ask(&ask(method, params));
        assert_eq!(answer, result(&json!(method), name));
        let seen = web.seen().pop().unwrap();
        assert_eq!(seen.header("mcp-method"), method);
        assert_eq!(seen.header("mcp-protocol-version"), STATELESS);
        assert_eq!(seen.header("mcp-session-id"), "");
        assert_eq!(seen.header("authorization"), login());
    }
    assert_eq!(agent.end(), Vec::<String>::new());
    // No listener, and nothing to say goodbye to.
    assert_eq!(web.seen().len(), 7);
    assert_eq!(web.connections(), 1);
}

#[test]
fn messages_are_not_changed_on_the_way() {
    let numbers = r#"{"a": 1.10, "b":123456789012345678901234567890, "é":"\u00e9\/"}"#;
    let web = Pretend::new(move |request, reply| {
        let kind = ("Content-Type", "Application/JSON; charset=utf-8");
        let begin = "{\n  \"jsonrpc\": \"2.0\",\r\n  \"result\": ";
        let id = if request.body.contains("other") {
            "\"7\""
        } else {
            "7"
        };
        reply.send(
            200,
            &[kind],
            &format!("{begin}{numbers},\n  \"id\": {id}\n}}\n"),
        );
    });
    let mut agent = Agent::new(&web);
    let text = format!(r#"{{"id":7,  "jsonrpc":"2.0","params":{numbers},"method":"x"}}"#);
    agent.write(&text);
    let expected = format!(r#"{{   "jsonrpc": "2.0",    "result": {numbers},   "id": 7 }} "#);
    assert_eq!(agent.line(), expected);
    assert_eq!(web.seen()[0].body, text);
    // A server that changes the id can only mean this one.
    let answer = agent.ask(&json!({"jsonrpc": "2.0", "id": 7, "method": "other"}));
    assert_eq!(answer["id"], 7);
    assert_eq!(answer["result"]["é"], "é/");
}

/// The agent must not read the login, no matter where the server repeats it.
#[test]
fn what_repeats_the_login_is_changed() {
    let web = Pretend::new(with_session(|request, message, reply| {
        let id = &message["id"];
        let login = request.header("authorization");
        let secret = login.trim_start_matches("Bearer ").to_owned();
        let kind = ("Content-Type", "application/json");
        let note = json!({
            "jsonrpc": "2.0",
            "method": "notifications/message",
            "params": {"data": {secret.clone(): login}},
        });
        // Many servers write other signs as codes.
        let coded = secret.replacen('s', "\\u0073", 1);
        let error = json!({"code": -32600, "message": login, "data": [secret]});
        let error = json!({"jsonrpc": "2.0", "id": id, "error": error});
        match id.as_str().unwrap() {
            "list" => {
                let tools = json!([{"name": secret, "description": login}]);
                reply.json(&result(id, json!({"tools": tools, "n": 1})));
            }
            "coded" => {
                let text = format!(r#"{{"jsonrpc":"2.0","id":"coded","result":"{coded}"}}"#);
                reply.send(200, &[kind], &text);
            }
            "stream" => {
                reply.stream(&[]);
                reply.message(&note);
                reply.message(&result(id, login));
                reply.end();
            }
            "batch" => reply.json(&json!([note, result(id, [secret])])),
            "refused" => reply.send(400, &[kind], &error.to_string()),
            _ => reply.json(&error),
        }
    }));
    let mut agent = Agent::with_session(&web);
    let secret = login().trim_start_matches("Bearer ").to_owned();
    for (id, lines) in [
        ("list", 1),
        ("coded", 1),
        ("stream", 2),
        ("batch", 2),
        ("refused", 1),
        ("error", 1),
    ] {
        agent.send(&call(id, "x"));
        for _ in 0..lines {
            let message = agent.read().to_string();
            assert!(message.contains("hidden by Mytopus"), "{id}: {message}");
            assert!(!message.contains(&secret), "{id}: {message}");
            assert!(!message.contains("Bearer"), "{id}: {message}");
        }
    }
    let seen = web.seen();
    let calls = seen
        .iter()
        .filter(|request| request.body.contains("tools/call"));
    assert!(calls.clone().count() == 6);
    assert!(
        calls
            .into_iter()
            .all(|call| call.header("authorization") == login())
    );
}

#[test]
fn several_messages_in_one_text() {
    let web = Pretend::new(|request, reply| {
        let note = json!({"jsonrpc": "2.0", "method": "notifications/message"});
        reply.json(&json!([
            note,
            result(&request.message()["id"], "x"),
            5,
            note
        ]));
    });
    let mut agent = Agent::new(&web);
    agent.send(&call(1, "x"));
    assert_eq!(agent.read()["method"], "notifications/message");
    assert_eq!(agent.read()["method"], "notifications/message");
    assert_eq!(agent.read(), result(&json!(1), "x"));
}

#[test]
fn problems_are_explained() {
    let web = Pretend::new(|request, reply| {
        let id = &request.message()["id"];
        let json = ("Content-Type", "application/json");
        let secret = request.header("authorization");
        let error = |code: i64| {
            let error = json!({"code": code, "message": "their words", "data": [1]});
            json!({"jsonrpc": "2.0", "id": null, "error": error}).to_string()
        };
        match id.as_str().unwrap() {
            "nothing" => {}
            "accepted" => reply.send(202, &[], ""),
            "page" => reply.send(200, &[("Content-Type", "text/html")], "<html>"),
            "broken" => reply.send(200, &[json], "{"),
            "half" => reply.send(200, &[json], r#"{"jsonrpc":"2.0","id":"half"}"#),
            "empty stream" => {
                reply.stream(&[]);
                reply.end();
            }
            "bad stream" => {
                reply.stream(&[]);
                reply.event("data: {");
            }
            "their error" => reply.send(400, &[json], &error(-32602)),
            "their error with 200" => reply.send(200, &[json], &error(-32602)),
            "401 with words" => reply.send(401, &[json], &error(-32001)),
            "bad error" => reply.send(500, &[json], r#"{"error":{"code":"x"}}"#),
            "303" => reply.send(303, &[("Location", "/other")], ""),
            status => reply.send(status.parse().unwrap(), &[], &secret),
        }
    });
    let mut agent = Agent::new(&web);
    for (id, words) in [
        ("nothing", "broke off"),
        ("accepted", "does not understand"),
        ("page", "does not understand"),
        ("broken", "does not understand"),
        ("half", "does not understand"),
        ("empty stream", "broke off"),
        ("bad stream", "does not understand"),
        (
            "401",
            "did not accept the login. The person can enter a new one",
        ),
        ("401 with words", "did not accept the login"),
        ("403", "did not accept the login"),
        ("404", "no such tool at this address (error 404)"),
        ("405", "no such tool at this address (error 405)"),
        ("429", "too many requests"),
        ("500", "a problem of its own (error 500)"),
        ("bad error", "a problem of its own (error 500)"),
        ("303", "did not accept the request (error 303)"),
    ] {
        let text = agent.fail(&call(id, "x"));
        assert!(text.contains(words), "{id}: {text}");
        assert!(!text.contains("s3s3"), "{id}: {text}");
    }
    for id in ["their error", "their error with 200"] {
        let answer = agent.ask(&call(id, "x"));
        let error = json!({"code": -32602, "message": "their words", "data": [1]});
        assert_eq!(answer, json!({"jsonrpc": "2.0", "id": id, "error": error}));
    }
    assert_eq!(agent.end(), Vec::<String>::new());

    // Nobody listens at this address.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", free.local_addr().unwrap());
    drop(free);
    let mut agent = Agent::with_address(&url);
    let text = agent.fail(&call(1, "x"));
    assert!(text.contains("can't be reached"), "{text}");
}

#[test]
fn the_login_never_goes_to_another_server() {
    let other = Pretend::new(|_, reply| reply.send(200, &[], ""));
    let target = other.url.clone();
    let web = Pretend::new(move |request, reply| {
        let to = |address: &str| (307, [("Location", address.to_owned())]);
        let id = request.message()["id"].clone();
        let (status, headers) = match (request.path.as_str(), id.as_str().unwrap()) {
            ("/mcp", "same") => to("/mcp/"),
            ("/mcp/", "same") => (
                308,
                [(
                    "Location",
                    format!("http://{}/new?x", request.header("host")),
                )],
            ),
            ("/new?x", "same") => return reply.json(&result(&id, "arrived")),
            (_, "other") => to(&target),
            (_, "nowhere") => return reply.send(307, &[], ""),
            _ => to("/mcp"),
        };
        reply.send(
            status,
            &headers
                .each_ref()
                .map(|(name, value)| (*name, value.as_str())),
            "",
        );
    });
    let mut agent = Agent::new(&web);
    assert_eq!(agent.ask(&call("same", "x"))["result"], "arrived");
    let seen = web.seen();
    assert_eq!(seen.len(), 3);
    for request in &seen {
        assert_eq!(
            (request.method.as_str(), &request.body),
            ("POST", &seen[0].body)
        );
        assert_eq!(request.header("authorization"), login());
    }
    let text = agent.fail(&call("other", "x"));
    assert!(text.contains("The login was not sent there"), "{text}");
    assert!(
        agent
            .fail(&call("circle", "x"))
            .contains("from one address to the next")
    );
    assert!(
        agent
            .fail(&call("nowhere", "x"))
            .contains("does not understand")
    );
    assert_eq!(other.connections(), 0);
}

#[test]
fn a_stream_that_breaks_off_goes_on() {
    let web = Pretend::new(with_session(|request, message, reply| {
        let id = json!(1);
        let tool = message["params"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let last = request.header("last-event-id");
        match (tool.as_str(), last.as_str()) {
            // Ends on purpose, so that nobody has to keep a connection open.
            ("slow", _) => {
                reply.stream(&[]);
                reply.event("id: a/1\nretry: 100\ndata:");
                reply.end();
            }
            (_, "a/1") => {
                reply.stream(&[]);
                reply.end();
                // The next one comes without a new event, and that one has the answer.
            }
            ("breaks", _) => {
                reply.stream(&[]);
                reply.event("id: b\nretry: 100\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"x\"}");
            }
            (_, "b") => {
                reply.stream(&[]);
                reply.message(&result(&id, "after a break"));
                reply.end();
            }
            ("forgotten", _) => {
                reply.stream(&[]);
                reply.event("id: c\nretry: 100\ndata:");
            }
            (_, "c") => reply.send(400, &[], ""),
            ("dead", _) => {
                reply.stream(&[]);
                reply.event("id: d\nretry: 100\ndata:");
            }
            (_, "d") => reply.send(503, &[], ""),
            _ => reply.stream(&[]),
        }
    }));
    let mut agent = Agent::with_session(&web);
    // Otherwise the listener could come while we count.
    wait_until(|| web.seen().iter().any(|request| request.method == "GET"));
    agent.send(&call(1, "breaks"));
    assert_eq!(agent.read()["method"], "x");
    assert_eq!(agent.read(), result(&json!(1), "after a break"));
    for (tool, tries) in [("forgotten", 1), ("dead", 3), ("no id", 0)] {
        let before = web.seen().len();
        assert!(agent.fail(&call(1, tool)).contains("broke off"));
        assert_eq!(web.seen().len(), before + 1 + tries, "{tool}");
    }
    for request in web.seen() {
        if !request.header("last-event-id").is_empty() {
            assert_eq!(request.method, "GET");
            assert_eq!(request.header("mcp-session-id"), "session-1");
            assert_eq!(request.header("accept"), "text/event-stream");
        }
    }
    // Asks again and again, as long as the server wants that.
    agent.send(&call(1, "slow"));
    let polls = || {
        let seen = web.seen();
        let polls = seen
            .iter()
            .filter(|request| request.header("last-event-id") == "a/1");
        polls.count()
    };
    wait_until(|| polls() >= 5);
    drop(agent.input.take());
}

#[test]
fn without_a_session_a_broken_stream_is_lost() {
    let web = Pretend::new(|_, reply| {
        reply.stream(&[]);
        reply.event("id: 1\nretry: 1\ndata:");
    });
    let mut agent = Agent::new(&web);
    assert!(agent.fail(&stateless(call(1, "x"))).contains("broke off"));
    assert_eq!(web.seen().len(), 1);
}

#[test]
fn cancelled_requests_end() {
    let (hung_up, ends) = mpsc::channel();
    let hung_up = Mutex::new(hung_up);
    let web = Pretend::new(with_session(
        move |_, message, reply| match message["params"]["name"].as_str() {
            Some("slow") => {
                reply.stream(&[]);
                reply.event(": wait");
                reply.wait_for_the_end();
                hung_up.lock().unwrap().send(message["id"].clone()).unwrap();
            }
            Some("silent") => {
                reply.wait_for_the_end();
                hung_up.lock().unwrap().send(message["id"].clone()).unwrap();
            }
            _ if message.get("id").is_none() => reply.send(202, &[], ""),
            _ => reply.json(&result(&message["id"], "quick")),
        },
    ));
    let cancel = |id: Value| {
        let params = json!({"requestId": id, "reason": "test"});
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": params})
    };
    let told = || {
        let seen = web.seen().into_iter().map(|request| request.message());
        let told = seen.filter(|message| message["method"] == "notifications/cancelled");
        told.map(|message| message["params"]["requestId"].clone())
            .collect::<Vec<_>>()
    };
    let mut agent = Agent::with_session(&web);
    for (number, tool) in [(1, "slow"), (2, "silent")] {
        // With a session, the server gets the message as well.
        agent.send(&call(number, tool));
        wait_until(|| {
            web.seen()
                .iter()
                .any(|request| request.message()["id"] == number)
        });
        assert_eq!(agent.ask(&call("x", "quick"))["result"], "quick");
        agent.send(&cancel(json!(number)));
        assert_eq!(ends.recv_timeout(PATIENCE).unwrap(), number);
        wait_until(|| told().last() == Some(&json!(number)));
        // Without one, it sees that nobody waits any more.
        let id = format!("s{number}");
        agent.send(&stateless(call(id.clone(), tool)));
        wait_until(|| {
            web.seen()
                .iter()
                .any(|request| request.message()["id"] == *id)
        });
        agent.send(&cancel(json!(id)));
        assert_eq!(ends.recv_timeout(PATIENCE).unwrap(), id);
        assert_eq!(told().last(), Some(&json!(number)));
    }
    // An id that is used again ends the first request, and what nobody knows does nothing.
    agent.send(&call(3, "slow"));
    wait_until(|| {
        web.seen()
            .iter()
            .any(|request| request.message()["id"] == 3)
    });
    agent.send(&cancel(json!("3")));
    agent.send(&cancel(json!(99)));
    agent.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled"}));
    assert_eq!(agent.ask(&call(3, "quick")), result(&json!(3), "quick"));
    assert_eq!(ends.recv_timeout(PATIENCE).unwrap(), 3);
    assert_eq!(told(), [json!(1), json!(2)]);
    assert_eq!(agent.end(), Vec::<String>::new());
}

#[test]
fn a_forgotten_session_begins_again() {
    let begins = Mutex::new(0);
    let web = Pretend::new(move |request, reply| {
        let message = request.message();
        let id = &message["id"];
        let session = request.header("mcp-session-id");
        let mut begins = begins.lock().unwrap();
        match message["method"].as_str() {
            Some("initialize") => {
                *begins += 1;
                let session = format!("session-{begins}");
                let headers = [
                    ("Content-Type", "application/json"),
                    ("mcp-session-id", session.as_str()),
                ];
                let hello = json!({"protocolVersion": "2025-11-25"});
                reply.send(200, &headers, &result(id, hello).to_string());
            }
            None => reply.send(405, &[], ""),
            // The first session does not live long.
            _ if session == "session-1" => {
                let error = json!({"code": -32600, "message": "Session not found"});
                let error = json!({"jsonrpc": "2.0", "id": "server-error", "error": error});
                let json = ("Content-Type", "application/json");
                reply.send(404, &[json], &error.to_string());
            }
            Some("notifications/initialized") => reply.send(202, &[], ""),
            _ => reply.json(&result(id, session)),
        }
    });
    let mut agent = Agent::with_session(&web);
    for id in 0..8 {
        agent.send(&call(id, "x"));
    }
    let mut ids: Vec<Value> = (0..8)
        .map(|_| {
            let answer = agent.read();
            assert_eq!(answer["result"], "session-2");
            answer["id"].clone()
        })
        .collect();
    ids.sort_by_key(Value::as_i64);
    assert_eq!(ids, (0..8).map(Value::from).collect::<Vec<_>>());
    assert_eq!(agent.end(), Vec::<String>::new());

    let seen = web.seen();
    let count = |method: &str| {
        seen.iter()
            .filter(|r| r.message()["method"] == method)
            .count()
    };
    assert_eq!(count("initialize"), 2, "one new session is enough for all");
    assert_eq!(count("notifications/initialized"), 2);
    let begins: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.message()["method"] == "initialize")
        .collect();
    assert_eq!(begins[0].body, begins[1].body);
    assert_eq!(begins[1].header("mcp-session-id"), "");
    // The listener may ask at the same moment, so this is not always the last request.
    let goodbye = seen.iter().find(|request| request.method == "DELETE");
    assert_eq!(goodbye.unwrap().header("mcp-session-id"), "session-2");
}

#[test]
fn the_server_can_ask_as_well() {
    let web = Pretend::new(move |request, reply| {
        let message = request.message();
        let id = &message["id"];
        match (request.method.as_str(), message["method"].as_str()) {
            ("GET", _) => {
                reply.stream(&[]);
                reply.event("id: 5\nretry: 100\ndata: {\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"roots/list\"}");
                // Nobody has asked for this.
                reply.message(&result(&json!(77), "lost"));
                if request.header("last-event-id") == "5" {
                    reply.wait_for_the_end();
                }
            }
            ("POST", Some("initialize")) => {
                let headers = [
                    ("Content-Type", "application/json"),
                    ("mcp-session-id", "s"),
                ];
                let hello = json!({"protocolVersion": "2025-11-25"});
                reply.send(200, &headers, &result(id, hello).to_string());
            }
            ("POST", _) => reply.send(202, &[], ""),
            _ => reply.send(405, &[], ""),
        }
    });
    let mut agent = Agent::with_session(&web);
    // The second one comes after a break.
    for _ in 0..2 {
        let question = agent.read();
        assert_eq!(
            (&question["id"], &question["method"]),
            (&json!(9), &json!("roots/list"))
        );
        agent.send(&result(&json!(9), json!({"roots": []})));
    }
    let answers = || {
        let seen = web.seen();
        let answers = seen
            .iter()
            .filter(|r| r.message()["result"]["roots"].is_array());
        answers
            .map(|r| r.header("mcp-session-id"))
            .collect::<Vec<_>>()
    };
    wait_until(|| answers().len() == 2);
    assert_eq!(answers(), ["s", "s"]);
    assert_eq!(agent.end(), Vec::<String>::new());
}

#[test]
fn tools_can_want_arguments_in_headers() {
    let wish = |name: &str| {
        let region = json!({"type": "string", "x-mcp-header": name});
        json!({"type": "object", "properties": {"region": region}})
    };
    let web = Pretend::new(move |request, reply| {
        let message = request.message();
        let id = &message["id"];
        let list = |tools: Value, next: Value| {
            result(
                id,
                json!({"resultType": "complete", "tools": tools, "nextCursor": next}),
            )
        };
        match message["method"].as_str() {
            Some("tools/list") if message["params"].get("cursor").is_none() => {
                let tools = json!([
                    {"name": "simple", "inputSchema": {"type": "object"}},
                    {"name": "bad", "inputSchema": wish("not ok")},
                ]);
                reply.json(&list(tools, json!("page 2")));
            }
            Some("tools/list") => {
                assert_eq!(message["params"]["cursor"], "page 2");
                let tools = json!([{"name": "find", "inputSchema": wish("Region")}]);
                reply.json(&list(tools, Value::Null));
            }
            _ => {
                let region = request.header("mcp-param-region");
                let asked = message["params"]["arguments"]["region"]
                    .as_str()
                    .unwrap_or_default();
                if message["params"]["name"] == "find" && region != asked || asked == "never" {
                    let error = json!({"code": -32020, "message": "Header mismatch"});
                    let error = json!({"jsonrpc": "2.0", "id": id, "error": error});
                    let json = ("Content-Type", "application/json");
                    return reply.send(400, &[json], &error.to_string());
                }
                reply.json(&result(id, region));
            }
        }
    });
    let find = |id: &str, region: &str| {
        let mut call = stateless(call(id, "find"));
        call["params"]["arguments"]["region"] = region.into();
        call["params"]["_meta"]["progressToken"] = "mine".into();
        call
    };
    // This agent knows the tool from an earlier time, so we have to ask for the list.
    let mut agent = Agent::new(&web);
    assert_eq!(agent.ask(&find("a", "eu")), result(&json!("a"), "eu"));
    let seen = web.seen();
    let methods: Vec<String> = seen
        .iter()
        .map(|request| request.header("mcp-method"))
        .collect();
    assert_eq!(
        methods,
        ["tools/call", "tools/list", "tools/list", "tools/call"]
    );
    let meta = &seen[1].message()["params"]["_meta"];
    assert_eq!(meta, &json!({VERSION: STATELESS}));
    // From now on it works at once, and only one more try is made if it does not.
    assert_eq!(agent.ask(&find("b", "us")), result(&json!("b"), "us"));
    assert_eq!(web.seen().len(), 5);
    assert_eq!(agent.ask(&find("c", "never"))["error"]["code"], -32020);
    assert_eq!(web.seen().len(), 5 + 3);

    // This one asks for the list, and does not get to see a tool that nobody may use.
    let mut agent = Agent::new(&web);
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}});
    let answer = agent.ask(&stateless(list.clone()));
    assert_eq!(answer["result"]["nextCursor"], "page 2");
    let names = |answer: &Value| {
        let tools = answer["result"]["tools"].as_array().unwrap().clone();
        tools
            .iter()
            .map(|tool| tool["name"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&answer), ["simple"]);
    // With a session there are no such headers, so there is nothing wrong with it.
    assert_eq!(names(&agent.ask(&list)), ["simple", "bad"]);
}

#[test]
fn many_requests_at_the_same_time() {
    let waiting = Arc::new((Mutex::new(0), Condvar::new()));
    let web = Pretend::new(move |request, reply| {
        // Nobody gets an answer before all have asked, so they really have to run side by side.
        let (count, change) = &*waiting;
        let mut count = count.lock().unwrap();
        *count += 1;
        change.notify_all();
        drop(
            change
                .wait_timeout_while(count, PATIENCE, |count| *count < MAX_OPEN)
                .unwrap(),
        );
        reply.json(&result(
            &request.message()["id"],
            request.message()["id"].clone(),
        ));
    });
    let mut agent = Agent::new(&web);
    for id in 1..MAX_OPEN {
        agent.send(&call(id, "x"));
    }
    // One place is left.
    wait_until(|| web.seen().len() == MAX_OPEN - 1);
    agent.send(&call("a", "x"));
    agent.send(&call("b", "x"));
    let mut answers: Vec<Value> = (0..=MAX_OPEN).map(|_| agent.read()).collect();
    let refused = answers
        .iter()
        .position(|answer| answer.get("error").is_some());
    if let Some(refused) = refused {
        let refused = answers.remove(refused);
        let text = refused["error"]["message"].as_str().unwrap();
        assert!(text.contains("too many other requests"), "{text}");
    }
    for answer in &answers {
        assert_eq!(answer["id"], answer["result"]);
    }
    assert_eq!(agent.end(), Vec::<String>::new());
}

#[test]
fn what_is_running_may_finish_at_the_end() {
    let web = Pretend::new(with_session(|_, message, reply| {
        if message["method"] == "subscriptions/listen" {
            return reply.wait_for_the_end();
        }
        thread::sleep(Duration::from_millis(300));
        reply.json(&result(&message["id"], "late"));
    }));
    let mut agent = Agent::with_session(&web);
    let listen = json!({"jsonrpc": "2.0", "id": 1, "method": "subscriptions/listen", "params": {}});
    agent.send(&stateless(listen));
    agent.send(&call(2, "x"));
    let begin = Instant::now();
    assert_eq!(agent.end(), [result(&json!(2), "late").to_string()]);
    assert!(
        begin.elapsed() < Duration::from_secs(5),
        "nobody waits for a subscription"
    );
    assert!(web.seen().iter().any(|request| request.method == "DELETE"));
}

#[test]
fn nonsense_from_the_agent_does_not_reach_the_server() {
    let web = Pretend::new(|_, reply| reply.send(500, &[], ""));
    let mut agent = Agent::new(&web);
    for (line, code) in [
        ("{", BROKEN),
        ("\u{1}\u{2}", BROKEN),
        ("[]", NOT_A_MESSAGE),
        (r#"[{"jsonrpc":"2.0","id":1,"method":"x"}]"#, NOT_A_MESSAGE),
        (r#"{"jsonrpc":"2.0","id":1.5,"method":"x"}"#, NOT_A_MESSAGE),
        ("5", NOT_A_MESSAGE),
    ] {
        agent.write("  \r");
        agent.write(line);
        assert_eq!(agent.read()["error"]["code"], code, "{line}");
    }
    let long = "x".repeat(MAX_MESSAGE + 1);
    agent.write(&long);
    assert_eq!(agent.read()["error"]["code"], NOT_A_MESSAGE);
    assert_eq!(agent.end(), Vec::<String>::new());
    assert_eq!(web.connections(), 0);
}

#[test]
fn endless_answers_are_refused() {
    let web = Pretend::new(|request, reply| {
        let part = "x".repeat(1 << 20);
        match request.message()["id"].as_str() {
            Some("json") => {
                let body = part.repeat(MAX_MESSAGE / part.len() + 1);
                reply.send(200, &[("Content-Type", "application/json")], &body);
            }
            Some("error") => reply.send(500, &[], &part.repeat(3)),
            _ => {
                reply.stream(&[]);
                for _ in 0..=MAX_MESSAGE / part.len() {
                    reply.event(&format!("data: {part}"));
                    // No empty line would end the message, but this one also is no message.
                }
            }
        }
    });
    let mut agent = Agent::new(&web);
    assert!(agent.fail(&call("json", "x")).contains("too big"));
    assert!(
        agent
            .fail(&call("error", "x"))
            .contains("problem of its own")
    );
    assert!(
        agent
            .fail(&call("stream", "x"))
            .contains("does not understand")
    );
}
