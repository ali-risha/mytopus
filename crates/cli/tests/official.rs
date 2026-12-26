//! Mytopus together with the official MCP library for Python, which is the agent, the server behind
//! `run-tool`, or both.
//!
//! These tests only run if the variable `MYTOPUS_TEST_PYTHON` holds the path of a Python that has
//! the library. See `official/README.md`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use common::{AGENT, Computer, Running, ask, call, program, request, stateless, use_every_tool};
use serde_json::{Value, json};

/// How the library can begin, and the version of MCP to which that leads if both sides know it.
const WAYS: [(&str, &str); 2] = [("legacy", "2025-11-25"), ("auto", "2026-07-28")];

struct Python {
    program: PathBuf,
    /// Version 1 of the library only knows the versions of MCP with `initialize`.
    is_old: bool,
}

/// Every Python that the tests are for.
fn pythons() -> Vec<Python> {
    let Some(programs) = std::env::var_os("MYTOPUS_TEST_PYTHON") else {
        println!("skipped, because MYTOPUS_TEST_PYTHON is not set");
        return Vec::new();
    };
    let question = "import importlib.metadata; print(importlib.metadata.version('mcp'))";
    let python = |program: PathBuf| {
        let mut command = Command::new(&program);
        let answer = command.args(["-I", "-c", question]).output().unwrap();
        let version = String::from_utf8(answer.stdout).unwrap();
        assert!(!version.is_empty(), "{program:?} has no library");
        println!("{program:?} has version {}", version.trim());
        let is_old = version.starts_with("1.");
        Python { program, is_old }
    };
    std::env::split_paths(&programs).map(python).collect()
}

/// An invented login, put together here so that no scanner mistakes it for a real one.
fn login() -> String {
    "s3".repeat(12)
}

fn script(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/official");
    folder.join(name)
}

impl Python {
    fn ways(&self) -> &'static [(&'static str, &'static str)] {
        if self.is_old { &WAYS[..1] } else { &WAYS }
    }

    fn start(&self, pc: &Computer, name: &str, args: &[&str]) -> Running {
        let mut command = Command::new(&self.program);
        command.arg("-I").arg(script(name)).args(args);
        command.env("API_KEY", login());
        Running::new(pc.prepare(command))
    }

    /// An agent that has the folder of the [`computer`] open, and starts our program.
    fn agent(&self, pc: &Computer, way: &str, args: &[&str]) -> Running {
        let (folder, program) = (code(pc), program());
        let start = [way, folder.to_str().unwrap(), program.to_str().unwrap()];
        self.start(pc, "client.py", &[&start[..], args].concat())
    }
}

fn code(pc: &Computer) -> PathBuf {
    pc.path("user/My Code/größe")
}

/// With a rule for everything and an area for a folder.
fn computer() -> Computer {
    let pc = Computer::ready();
    pc.save("instruction", "Language", "Answer in German.");
    fs::create_dir_all(code(&pc)).unwrap();
    let work = json!({"title": "Work", "folders": [code(&pc)], "agents": [AGENT]});
    ask(&pc.app(), "areas.save", work);
    pc
}

fn save_tool(pc: &Computer, name: &str, tool: &Value, login: &str) {
    pc.save("tool", name, &tool.to_string());
    let secret = json!({"name": format!("{name}/API_KEY"), "value": login});
    ask(&pc.app(), "secrets.set", secret);
}

fn save_web(pc: &Computer, name: &str, url: &str, login: &str) {
    let header = format!("Bearer ${{secret:{name}/API_KEY}}");
    let tool = json!({"type": "http", "url": url, "headers": {"Authorization": header}});
    save_tool(pc, name, &tool, login);
}

#[test]
fn an_official_agent_uses_every_tool() {
    for python in pythons() {
        for (way, version) in python.ways() {
            let pc = computer();
            let mut agent = python.agent(&pc, way, &["mcp", "--agent", AGENT]);
            let hello = agent.hello(json!({}));
            assert_eq!(hello["result"]["protocolVersion"], *version);
            let list = agent.ask(&request(1, "tools/list", json!({})));
            assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 10);
            use_every_tool(&mut agent);
            // In the newest version, a server has no way to ask for the open folders.
            let start = agent.done("start", json!({}));
            let is_work = start.starts_with("This work belongs to the area work");
            assert_eq!(is_work, *way == "legacy", "{start}");
            let end = agent.end();
            assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
            // The library waits for two seconds before it ends a server by force.
            assert!(end.time < Duration::from_secs(2), "{:?}", end.time);
        }
    }
}

#[test]
fn an_official_server_gets_its_login_from_us() {
    let pythons = pythons();
    for server in &pythons {
        let pc = computer();
        let tool = json!({
            "type": "stdio", "command": server.program,
            "args": ["-I", script("server.py"), "program"],
            "env": {"API_KEY": {"secret": "official/API_KEY"}},
        });
        save_tool(&pc, "official", &tool, &login());
        for python in &pythons {
            for (way, _) in python.ways() {
                let run = ["run-tool", "--agent", AGENT, "official"];
                let mut agent = python.agent(&pc, way, &run);
                agent.hello(json!({}));
                assert_eq!(agent.done("login", json!({})), login());
                assert_eq!(agent.done("add", json!({"a": 2, "b": 3})), "5");
                let end = agent.end();
                assert_eq!(end.code, Some(0), "{}", end.errors);
            }
        }
    }
}

#[test]
fn official_servers_on_the_web_work_through_us() {
    let pythons = pythons();
    for server in &pythons {
        thread::scope(|scope| {
            for options in ["web", "web json", "web stateless", "web json stateless"] {
                let options: Vec<&str> = options.split(' ').collect();
                let pythons = &pythons;
                scope.spawn(move || {
                    let pc = computer();
                    let mut web = server.start(&pc, "server.py", &options);
                    let url = web.line();
                    save_web(&pc, "web", &url, &login());
                    save_web(&pc, "locked", &url, "wrong");
                    a_plain_agent_uses_the_web(&pc, server, &options);
                    for python in pythons {
                        for (way, version) in python.ways() {
                            let version = if server.is_old { WAYS[0].1 } else { version };
                            let agent = ["run-tool", "--agent", AGENT, "web"];
                            let agent = python.agent(&pc, way, &agent);
                            an_official_agent_uses_the_web(agent, version, &options);
                        }
                    }
                });
            }
        });
    }
}

fn an_official_agent_uses_the_web(mut agent: Running, version: &str, options: &[&str]) {
    let hello = agent.hello(json!({}));
    assert_eq!(hello["result"]["protocolVersion"], version);
    let list = agent.ask(&request(1, "tools/list", json!({})));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(agent.done("add", json!({"a": 2, "b": 3})), "5");
    let hello = agent.done("greet", json!({"name": "Zoë ☕"}));
    assert_eq!(hello, "Hello Zoë ☕!");
    assert_eq!(agent.done("count", json!({"to": 3})), "done");
    let has_session = version == WAYS[0].1 && !options.contains(&"stateless");
    let later = agent.done("later", json!({}));
    let expected = match has_session && !options.contains(&"json") {
        true => "You have called again.",
        false => "The line was never cut.",
    };
    assert_eq!(later, expected);
    if has_session {
        // The server asks a question of its own before it answers.
        let folders = agent.done("folders", json!({}));
        assert!(folders.starts_with("file:///"), "{folders}");
        assert!(folders.ends_with("/My%20Code/gr%C3%B6%C3%9Fe"), "{folders}");
    }
    let end = agent.end();
    assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
    assert!(end.time < Duration::from_secs(2), "{:?}", end.time);
}

/// What only shows on the way itself, without the library in the agent.
fn a_plain_agent_uses_the_web(pc: &Computer, server: &Python, options: &[&str]) {
    let run_tool = |name| Running::new(pc.program(&["run-tool", "--agent", AGENT, name]));
    let mut agent = run_tool("web");
    agent.hello(json!({}));
    let mut count = call("count", "count", json!({"to": 3}));
    count["params"]["_meta"] = json!({"progressToken": "steps"});
    agent.send(&count);
    let mut steps = 0;
    let answer = loop {
        let message = agent.read();
        if message["id"] == "count" {
            break message;
        }
        assert_eq!(message["params"]["progressToken"], "steps", "{message}");
        steps += 1;
    };
    let text = &answer["result"]["content"][0]["text"];
    assert_eq!(text, "done", "{answer}");
    // A single JSON text has no room for anything but the answer.
    assert_eq!(steps, if options.contains(&"json") { 0 } else { 3 });
    assert_eq!(agent.end().code, Some(0));

    if !server.is_old {
        // This server wants the name in a header as well. An agent that has never asked for the
        // list of tools can't know that, so we have to find it out.
        let mut agent = run_tool("web");
        let greet = call(1, "greet", json!({"name": "Zoë ☕"}));
        let answer = agent.ask(&stateless(greet));
        let text = &answer["result"]["content"][0]["text"];
        assert_eq!(text, "Hello Zoë ☕!", "{answer}");
        assert_eq!(agent.end().code, Some(0));
    }

    let mut agent = run_tool("locked");
    let hello = agent.hello(json!({}));
    let text = hello["error"]["message"].as_str().unwrap();
    assert!(text.contains("did not accept the login"), "{text}");
}
