//! Starts the real program on a pretend computer.
//!
//! Every start goes through [`Computer::prepare`], which gives the program temporary folders and a
//! keychain in a file. So no test can ever reach the real folders, agents or logins.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use mytopus_agents::{Machine, Os};
use mytopus_app::{App, Places};
use serde_json::{Value, json};
use tempfile::TempDir;

/// Nothing here takes this long, unless it hangs.
pub const PATIENCE: Duration = Duration::from_secs(30);
/// The agent that is connected on a computer that is [ready](Computer::ready).
pub const AGENT: &str = "other-test";

/// The program that is tested. Whoever runs the tests on another computer than the one on which
/// they were built can say where it is.
pub fn program() -> PathBuf {
    let here = env!("CARGO_BIN_EXE_mytopus");
    std::env::var_os("CARGO_BIN_EXE_mytopus").map_or(here.into(), PathBuf::from)
}

pub struct Computer {
    dir: TempDir,
}

impl Computer {
    /// Mytopus was just installed, and there is no brain yet.
    pub fn new() -> Self {
        // Many people have a space or an accent in the name of their folder.
        let mut name = tempfile::Builder::new();
        let dir = name.prefix("Zoë's PC ").tempdir().unwrap();
        let computer = Self { dir };
        fs::create_dir_all(computer.path("user")).unwrap();
        fs::create_dir(computer.path("home")).unwrap();
        // For `app`, which can't be told by a variable.
        fs::write(computer.path("home/keychain"), "file\n").unwrap();
        fs::write(computer.path("program"), "the program").unwrap();
        computer
    }

    /// With a brain and a connected agent.
    pub fn ready() -> Self {
        let computer = Self::new();
        let app = computer.app();
        ask(&app, "setup.create", json!({"computer_name": "Test"}));
        ask(&app, "agents.other", json!({"name": "Test"}));
        computer
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The app of the person on the same computer.
    pub fn app(&self) -> App {
        let os = match std::env::consts::OS {
            "windows" => Os::Windows,
            "macos" => Os::Mac,
            _ => Os::Linux,
        };
        App::new(Places {
            home: self.path("home"),
            brain: self.path("user/Mytopus"),
            machine: Machine {
                os,
                home: self.path("user"),
                vars: BTreeMap::new(),
            },
            program: self.path("program"),
        })
    }

    /// The real program with these arguments.
    pub fn program(&self, args: &[&str]) -> Command {
        let mut command = Command::new(program());
        command.args(args);
        self.prepare(command)
    }

    /// Lets a command run on this computer, and not on the real one.
    pub fn prepare(&self, mut command: Command) -> Command {
        command
            .env("MYTOPUS_USER_HOME", self.path("user"))
            .env("MYTOPUS_HOME", self.path("home"))
            .env("MYTOPUS_BRAIN", self.path("user/Mytopus"))
            .env("MYTOPUS_KEYSTORE", "file")
            // The tests themselves can run inside an agent.
            .env_remove("CLAUDE_PROJECT_DIR")
            .current_dir(self.path("user"));
        command
    }

    /// The tools of the shared memory, as an agent starts them.
    pub fn server(&self, agent: &str) -> Running {
        Running::new(self.program(&["mcp", "--agent", agent]))
    }

    /// Saves something as the person.
    pub fn save(&self, kind: &str, title: &str, text: &str) {
        let item = json!({"kind": kind, "area": "personal", "title": title, "text": text});
        ask(&self.app(), "items.save", item);
    }
}

pub fn ask(app: &App, method: &str, params: Value) -> Value {
    match app.call(method, params) {
        Ok(answer) => answer,
        Err(problem) => panic!("{method}: {problem:?}"),
    }
}

/// A program that is running. It never outlives its test.
pub struct Running {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
    errors: Option<JoinHandle<String>>,
}

/// What is left when a program has ended.
#[derive(Debug)]
pub struct End {
    pub code: Option<i32>,
    /// The lines that nobody had read before.
    pub output: Vec<String>,
    pub errors: String,
    pub time: Duration,
}

impl Running {
    pub fn new(mut command: Command) -> Self {
        let command = command.stdin(Stdio::piped());
        let command = command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let (sender, output) = mpsc::channel();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        thread::spawn(move || {
            for line in lines {
                let _ = sender.send(line.expect("the output is valid text"));
            }
        });
        let mut stderr = child.stderr.take().unwrap();
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        Self {
            input: child.stdin.take(),
            child,
            output,
            errors: Some(errors),
        }
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Writes bytes as they are.
    pub fn write(&mut self, bytes: &[u8]) {
        assert!(self.has_taken(bytes), "the program has ended");
    }

    /// The same for a program that can have ended.
    pub fn has_taken(&mut self, bytes: &[u8]) -> bool {
        let input = self.input.as_mut().unwrap();
        input.write_all(bytes).and_then(|()| input.flush()).is_ok()
    }

    pub fn send(&mut self, message: &Value) {
        self.write(format!("{message}\n").as_bytes());
    }

    pub fn line(&mut self) -> String {
        match self.output.recv_timeout(PATIENCE) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("nothing was said"),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let errors = self.errors.take().unwrap().join().unwrap();
                panic!("the program has ended: {errors}")
            }
        }
    }

    pub fn read(&mut self) -> Value {
        let line = self.line();
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("only JSON is allowed here: {line}"))
    }

    pub fn ask(&mut self, message: &Value) -> Value {
        self.send(message);
        self.read()
    }

    /// Begins in the way of the versions with `initialize`.
    pub fn hello(&mut self, capabilities: Value) -> Value {
        let params = json!({
            "protocolVersion": "2025-11-25", "capabilities": capabilities,
            "clientInfo": {"name": "test", "version": "1"},
        });
        let answer = self.ask(&request("hello", "initialize", params));
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        answer
    }

    /// Uses a tool. Returns its text, and whether it is an error.
    pub fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let answer = self.ask(&call(tool, tool, arguments));
        assert_eq!(answer["id"], tool, "{answer}");
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("no text: {answer}"));
        (text.to_owned(), result["isError"] == true)
    }

    /// The same for a tool that has to work.
    pub fn done(&mut self, tool: &str, arguments: Value) -> String {
        let (text, is_error) = self.call(tool, arguments);
        assert!(!is_error, "{tool}: {text}");
        text
    }

    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// Ends the program from outside, without asking it.
    pub fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    fn wait(&mut self) -> ExitStatus {
        let begin = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(begin.elapsed() < PATIENCE, "the program does not end");
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// What still comes until nobody writes any more. That can be another program that was
    /// started by this one.
    pub fn rest(&self) -> Vec<String> {
        let begin = Instant::now();
        let mut lines = Vec::new();
        loop {
            let time = PATIENCE.saturating_sub(begin.elapsed());
            match self.output.recv_timeout(time) {
                Ok(line) => lines.push(line),
                Err(mpsc::RecvTimeoutError::Disconnected) => return lines,
                Err(mpsc::RecvTimeoutError::Timeout) => panic!("somebody still writes"),
            }
        }
    }

    /// Closes the input and waits for the end.
    pub fn end(mut self) -> End {
        self.close_input();
        self.finish()
    }

    /// Waits for the end, with the input still open.
    pub fn finish(&mut self) -> End {
        let begin = Instant::now();
        let status = self.wait();
        let time = begin.elapsed();
        let output = self.rest();
        let errors = self.errors.take().unwrap().join().unwrap();
        End {
            code: status.code(),
            output,
            errors,
            time,
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn request(id: impl Into<Value>, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id.into(), "method": method, "params": params})
}

pub fn call(id: impl Into<Value>, tool: &str, arguments: Value) -> Value {
    let params = json!({"name": tool, "arguments": arguments});
    request(id, "tools/call", params)
}

/// The id in an answer such as `Saved as [0a1b2c3d].`
pub fn id_in(text: &str) -> String {
    let id = text
        .strip_prefix("Saved as [")
        .and_then(|rest| rest.strip_suffix("]."));
    id.unwrap_or_else(|| panic!("it was not saved: {text}"))
        .to_owned()
}

/// Uses all tools of the shared memory, in which the person has saved the rule “Answer in German.”
pub fn use_every_tool(server: &mut Running) {
    let start = server.done("start", json!({}));
    assert!(start.contains("Answer in German."), "{start}");
    let coffee = json!({"title": "Coffee ☕", "text": "No sugar, *ever*."});
    let id = id_in(&server.done("remember", coffee));
    let found = server.done("recall", json!({"query": "sugar"}));
    assert!(found.contains("Coffee ☕"), "{found}");
    assert!(found.contains(&id), "{found}");
    server.done("forget", json!({"ids": [id]}));
    let found = server.done("recall", json!({"query": "sugar"}));
    assert!(!found.contains("Coffee"), "{found}");

    let skill = "---\nname: tidy\ndescription: Tidy up.\n---\nDo it.";
    let skill = json!({"kind": "skill", "title": "tidy", "text": skill});
    server.done("propose", skill);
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

/// The same message in the way of version 2026-07-28, which has no `initialize`.
pub fn stateless(mut message: Value) -> Value {
    message["params"]["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    message
}
