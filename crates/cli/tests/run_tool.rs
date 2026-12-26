//! `mytopus run-tool`, started in the way agents do it: tools that are programs, and tools on the
//! web.

mod common;
// The tests of the bridge itself need more of it than these here.
#[allow(dead_code)]
#[path = "../src/run_tool/web/pretend.rs"]
mod pretend;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::{AGENT, Computer, Running, ask, call, program, request, stateless};
use pretend::Pretend;
use serde_json::{Value, json};

/// An invented login, put together here so that no scanner mistakes it for a real one.
fn login() -> String {
    "s3".repeat(12)
}

/// What the pretend tool does depends on its first argument.
const TOOL: &str = if cfg!(windows) {
    "@echo off\r\n\
     if \"%~1\"==\"login\" echo login=%API_KEY% mode=%MODE%\r\n\
     if \"%~1\"==\"copy\" findstr \"^\"\r\n\
     if \"%~1\"==\"wait\" echo ready& findstr \"^\"\r\n\
     if \"%~1\"==\"end\" exit /b 300\r\n\
     if \"%~1\"==\"pass on\" \"%MYTOPUS_FOR_TEST%\" %2\r\n\
     if \"%~1\"==\"neighbour\" neighbour\r\n"
} else {
    "#!/bin/sh\n\
     case \"$1\" in\n\
     login) echo \"login=$API_KEY mode=$MODE\" ;;\n\
     copy) cat ;;\n\
     wait) echo ready; exec cat ;;\n\
     end) exit 30 ;;\n\
     'pass on') \"$MYTOPUS_FOR_TEST\" \"$2\" ;;\n\
     neighbour) neighbour ;;\n\
     esac\n"
};
const EXIT_CODE: i32 = if cfg!(windows) { 300 } else { 30 };

/// Puts a script there that can be started. Returns its path with the ending.
fn script(path: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let path = match cfg!(windows) {
        true => path.with_extension("cmd"),
        false => path.to_owned(),
    };
    fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// A computer with the pretend tool in a folder of its own.
fn computer() -> Computer {
    let pc = Computer::ready();
    script(&pc.path("user/My Tools/some-tool"), TOOL);
    pc
}

fn save_program(pc: &Computer, name: &str, command: &str, args: &[&str]) {
    let env = json!({"API_KEY": {"secret": format!("{name}/API_KEY")}, "MODE": "a b"});
    let tool = json!({"type": "stdio", "command": command, "args": args, "env": env});
    pc.save("tool", name, &tool.to_string());
    save_login(pc, &format!("{name}/API_KEY"));
}

fn save_login(pc: &Computer, name: &str) {
    let secret = json!({"name": name, "value": login()});
    ask(&pc.app(), "secrets.set", secret);
}

/// The way an agent starts a tool. The folder of the pretend tool is in its `PATH`.
fn start(pc: &Computer, name: &str) -> Command {
    let mut command = pc.program(&["run-tool", "--agent", AGENT, name]);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::env::split_paths(&path).chain([pc.path("user/My Tools")]);
    command.env("PATH", std::env::join_paths(folders).unwrap());
    command.env("MYTOPUS_FOR_TEST", program());
    command
}

#[test]
fn a_program_gets_its_login_and_everything_else_goes_through() {
    let pc = computer();
    let full = pc.path("user/My Tools/some-tool");
    save_program(&pc, "by name", "some-tool", &["login"]);
    save_program(&pc, "by path", full.to_str().unwrap(), &["login"]);
    save_program(&pc, "copy", "some-tool", &["copy"]);
    save_program(&pc, "end", "some-tool", &["end"]);
    for name in ["by name", "by path"] {
        let end = Running::new(start(&pc, name)).end();
        assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
        assert_eq!(end.output, [format!("login={} mode=a b", login())]);
    }
    let mut copy = Running::new(start(&pc, "copy"));
    copy.write("first ü\nsecond\n".as_bytes());
    let end = copy.end();
    assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
    assert_eq!(end.output, ["first ü", "second"]);
    assert_eq!(Running::new(start(&pc, "end")).end().code, Some(EXIT_CODE));
}

/// The settings of a tool can come from another computer, so nothing in them may become a second
/// command.
#[test]
fn arguments_arrive_as_they_are() {
    let pc = computer();
    for (number, argument) in [
        "a b",
        "x&echo hacked",
        "x|echo hacked",
        "%PATH%",
        "$PATH `echo hacked`",
        "\"quoted\" & \"more\"",
        "^%\\\"",
        "größe文",
        "",
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("tool {number}");
        save_program(&pc, &name, "some-tool", &["pass on", argument]);
        let end = Running::new(start(&pc, &name)).end();
        // Our own program does not know such a command, and says which one that was.
        assert_eq!(end.output, Vec::<String>::new(), "{argument}");
        let expected = format!("unrecognized subcommand '{argument}'");
        assert!(end.errors.contains(&expected), "{argument}: {}", end.errors);
    }
    // There is no safe way to hand this over to a script on Windows.
    save_program(
        &pc,
        "two lines",
        "some-tool",
        &["pass on", "a\r\necho hacked"],
    );
    let end = Running::new(start(&pc, "two lines")).end();
    assert_eq!(end.output, Vec::<String>::new());
    if cfg!(windows) {
        assert!(
            end.errors.contains("can't be passed on safely"),
            "{}",
            end.errors
        );
    }
}

#[test]
fn programs_in_the_current_folder_are_never_started() {
    let pc = computer();
    // A folder with files of somebody else, which the agent has open.
    let project = pc.path("user/project");
    let trap = if cfg!(windows) {
        "@echo trap\r\n"
    } else {
        "#!/bin/sh\necho trap\n"
    };
    for name in ["tool", "neighbour", "sub/tool"] {
        script(&project.join(name), trap);
    }
    for (name, command) in [
        ("name", "tool"),
        ("dot", "./tool"),
        ("folder", "sub/tool"),
        ("back", "..\\project\\tool"),
    ] {
        save_program(&pc, name, command, &[]);
        let mut command = start(&pc, name);
        // Even if somebody wants the current folder to be searched.
        let path = std::env::join_paths(["", ".", "sub"]).unwrap();
        command.env("PATH", path).current_dir(&project);
        let end = Running::new(command).end();
        assert_eq!((end.code, end.output.len()), (Some(1), 0), "{end:?}");
        assert!(
            end.errors.contains(&format!("The tool “{name}”")),
            "{}",
            end.errors
        );
        assert!(!end.errors.contains("project"), "{}", end.errors);
    }
    // Also not by a script that we start.
    save_program(&pc, "neighbour", "some-tool", &["neighbour"]);
    let mut command = start(&pc, "neighbour");
    command.current_dir(&project);
    let end = Running::new(command).end();
    assert_eq!(end.output, Vec::<String>::new());
    assert!(!end.errors.contains("trap"));
}

#[test]
fn a_tool_ends_together_with_us() {
    let pc = computer();
    save_program(&pc, "wait", "some-tool", &["wait"]);
    let mut tool = Running::new(start(&pc, "wait"));
    assert_eq!(tool.line(), "ready");
    // Our end comes without a warning, and the input of the tool is still open. Its output only
    // ends when all programs behind it have ended. On Windows, that includes what the tool has
    // started itself. Elsewhere the tool has taken our place, so whoever ends us ends the tool,
    // and nothing else, just as without Mytopus. That is why it is a single program here.
    tool.kill();
    assert_eq!(tool.rest(), Vec::<String>::new());
}

#[test]
fn problems_are_explained_and_no_login_is_shown() {
    let pc = computer();
    let secret = json!({"X": {"secret": "no login/X"}, "Y": login()});
    let tool = json!({"type": "stdio", "command": "some-tool", "args": [], "env": secret});
    pc.save("tool", "no login", &tool.to_string());
    save_program(&pc, "missing", "surely-not-there", &[&login()]);
    save_program(&pc, "npx", "npx", &["x"]);
    let explain = |command: Command| {
        let end = Running::new(command).end();
        assert_eq!((end.code, end.output.len()), (Some(1), 0), "{end:?}");
        assert!(!end.errors.contains(&login()), "{}", end.errors);
        assert!(!end.errors.contains("panicked"), "{}", end.errors);
        end.errors
    };
    for (name, words) in [
        (
            "no login",
            "The login “no login/X” is not saved on this computer.\nThe person can enter it in the Mytopus app.",
        ),
        ("missing", "needs a program that is not on this computer"),
        (
            "nothing",
            "The tool connection “nothing” is not there for this agent.",
        ),
    ] {
        let text = explain(start(&pc, name));
        assert!(text.contains(words), "{name}: {text}");
    }
    // Without Node.js, somebody has to know that this is what is missing.
    let mut command = start(&pc, "npx");
    command.env("PATH", pc.path("user"));
    let text = explain(command);
    assert!(text.contains("npx, which comes with Node.js"), "{text}");

    let stranger = pc.program(&["run-tool", "--agent", "claude-code", "npx"]);
    let text = explain(stranger);
    assert!(text.contains("not connected"), "{text}");
    let empty = Computer::new();
    let text = explain(start(&empty, "npx"));
    assert!(text.contains("Set up Mytopus"), "{text}");
}

/// The tools of Mytopus itself are a real MCP server, so they can stand for any other one.
#[test]
fn an_agent_talks_to_a_program() {
    let pc = computer();
    let command = program();
    let args = ["mcp", "--agent", AGENT];
    save_program(&pc, "itself", command.to_str().unwrap(), &args);
    let mut tool = Running::new(start(&pc, "itself"));
    assert_eq!(
        tool.hello(json!({}))["result"]["serverInfo"]["name"],
        "mytopus"
    );
    tool.done("remember", json!({"title": "Through", "text": "It works."}));
    assert!(
        tool.done("recall", json!({"query": "works"}))
            .contains("Through")
    );
    let end = tool.end();
    assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
    assert!(end.time < Duration::from_secs(2), "{:?}", end.time);
}

#[test]
fn an_agent_talks_to_a_server_on_the_web() {
    let pc = computer();
    let web = Pretend::new(|request, reply| {
        let message = request.message();
        let answer =
            |result: Value| json!({"jsonrpc": "2.0", "id": message["id"], "result": result});
        match (request.method.as_str(), message["method"].as_str()) {
            (_, Some("initialize")) => {
                let json = ("Content-Type", "application/json");
                let hello = json!({"protocolVersion": "2025-11-25"});
                reply.send(
                    200,
                    &[json, ("Mcp-Session-Id", "s-1")],
                    &answer(hello).to_string(),
                );
            }
            ("POST", Some("tools/call")) => {
                reply.stream(&[]);
                reply.message(&answer(
                    json!({"content": [{"type": "text", "text": "ü ✓"}]}),
                ));
                reply.end();
            }
            ("POST", _) => reply.send(202, &[], ""),
            ("DELETE", _) => reply.send(204, &[], ""),
            _ => reply.send(405, &[], ""),
        }
    });
    let headers = json!({"Authorization": "Bearer ${secret:web/Authorization}"});
    let tool = json!({"type": "http", "url": web.url, "headers": headers});
    pc.save("tool", "web", &tool.to_string());
    save_login(&pc, "web/Authorization");

    let mut tool = Running::new(start(&pc, "web"));
    assert_eq!(
        tool.hello(json!({}))["result"]["protocolVersion"],
        "2025-11-25"
    );
    assert_eq!(tool.done("find", json!({})), "ü ✓");
    let answer = tool.ask(&stateless(call("new", "find", json!({}))));
    assert_eq!(answer["id"], "new");
    let end = tool.end();
    assert_eq!(
        (end.code, end.errors.as_str(), end.output.len()),
        (Some(0), "", 0)
    );
    assert!(end.time < Duration::from_secs(2), "{:?}", end.time);
    let seen = web.seen();
    assert!(seen.iter().any(|request| request.method == "DELETE"));
    for request in seen {
        assert_eq!(
            request.header("authorization"),
            format!("Bearer {}", login())
        );
    }

    // Everybody on the way could read this login.
    let headers = json!({"Authorization": {"secret": "open/Authorization"}});
    let tool = json!({"type": "http", "url": "http://example.com/mcp", "headers": headers});
    pc.save("tool", "open", &tool.to_string());
    save_login(&pc, "open/Authorization");
    let end = Running::new(start(&pc, "open")).end();
    assert_eq!((end.code, end.output.len()), (Some(1), 0), "{end:?}");
    assert!(end.errors.contains("http://"), "{end:?}");
}

#[test]
fn a_server_that_is_not_there_is_explained_in_the_chat() {
    let pc = computer();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", free.local_addr().unwrap());
    drop(free);
    let tool = json!({"type": "http", "url": url, "headers": {}});
    pc.save("tool", "gone", &tool.to_string());
    let mut tool = Running::new(start(&pc, "gone"));
    let answer = tool.ask(&request(1, "initialize", json!({})));
    let text = answer["error"]["message"].as_str().unwrap();
    assert!(text.contains("can't be reached"), "{text}");
    assert_eq!(tool.end().code, Some(0));
}
