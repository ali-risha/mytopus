//! `mytopus hook`, started in the way agents do it. The most important thing about it is that
//! nobody ever notices when something goes wrong.

mod common;

use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{AGENT, Computer, Running, ask, program};
use mytopus_agents::connectors::hook_output;
use serde_json::{Value, json};

/// No agent has to wait longer than this, whatever happens.
const LIMIT: Duration = Duration::from_secs(3);
/// After this time Mytopus says nothing rather than let the agent wait.
const GIVES_UP: Duration = Duration::from_secs(2);
/// So long it waits for its input.
const WAITS: Duration = Duration::from_secs(1);
/// When this computer is busy with something else, one start can take too long, and then there is no
/// note. So the tests try again.
const TRIES: usize = 25;

/// The agents that can run a program at the start of a chat, with the file in which they are told
/// about it.
const AGENTS: [(&str, &str); 5] = [
    ("claude-code", ".claude/settings.json"),
    ("codex", ".codex/hooks.json"),
    ("cursor", ".cursor/hooks.json"),
    ("copilot", ".copilot/hooks/mytopus.json"),
    ("antigravity", ".gemini/config/hooks.json"),
];

/// A brain with an area for this folder, and a rule in it.
fn computer() -> (Computer, PathBuf) {
    let pc = Computer::ready();
    let code = pc.path("user/My Code");
    fs::create_dir_all(&code).unwrap();
    let ids: Vec<&str> = AGENTS.iter().map(|(id, _)| *id).chain([AGENT]).collect();
    let app = pc.app();
    ask(
        &app,
        "areas.save",
        json!({"title": "Work", "folders": [code], "agents": ids}),
    );
    let rule = json!({
        "kind": "instruction", "area": "work", "title": "Tests",
        "text": "Run the tests first, “always” ✓.",
    });
    ask(&app, "items.save", rule);
    (pc, code)
}

fn connect(pc: &Computer, agent: &str) {
    let app = pc.app();
    let options = json!({
        "text": true, "skills": true, "tools": true, "extras": true, "start_note": true,
    });
    let request = json!({"id": agent, "options": options});
    let preview = ask(&app, "agents.preview", request);
    let request = json!({"id": agent, "options": options, "stamp": preview["stamp"]});
    ask(&app, "agents.connect", request);
}

/// What these agents write to the program.
fn input(agent: &str, folder: &str) -> Value {
    match agent {
        "cursor" => json!({
            "conversation_id": "1", "hook_event_name": "sessionStart", "cursor_version": "3",
            "workspace_roots": [folder], "user_email": null,
        }),
        "antigravity" => json!({"cwd": "", "workspacePaths": [folder], "sessionId": "1"}),
        "copilot" => json!({"timestamp": 1, "cwd": folder, "source": "new"}),
        _ => json!({
            "session_id": "1", "transcript_path": null, "cwd": folder,
            "hook_event_name": "SessionStart", "source": "startup",
        }),
    }
}

/// Starts this command, hands over the input, and checks what has to be true every time.
fn run(command: impl Fn() -> Command, input: Option<&[u8]>) -> Vec<String> {
    let mut times = Vec::new();
    let mut last = None;
    while times.len() < TRIES {
        let begin = Instant::now();
        let mut hook = Running::new(command());
        let mut has_all = true;
        let end = match input {
            Some(input) => {
                has_all = hook.has_taken(input);
                hook.end()
            }
            // The agent never says anything, and does not close the input either.
            None => hook.finish(),
        };
        assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
        let time = begin.elapsed();
        times.push(time);
        if !has_all {
            assert!(time >= WAITS, "it did not take everything");
            continue;
        }
        if time < GIVES_UP {
            return end.output;
        }
        if time < LIMIT {
            last = Some(end.output);
        }
    }
    last.unwrap_or_else(|| panic!("it took {times:?}"))
}

fn hook(pc: &Computer, agent: &str, input: Option<&[u8]>) -> Vec<String> {
    run(|| pc.program(&["hook", agent, "session-start"]), input)
}

#[test]
fn every_agent_gets_the_note_in_its_own_form() {
    let (pc, code) = computer();
    let code = code.to_str().unwrap();
    for (agent, _) in AGENTS {
        connect(&pc, agent);
        let session = pc.app().session(agent, None, Some(code.into()));
        let note = session.start_note().unwrap();
        assert!(note.contains("Run the tests first, “always” ✓."), "{note}");
        let expected = [hook_output(agent, &note).unwrap()];
        let said = input(agent, code).to_string();
        assert_eq!(hook(&pc, agent, Some(said.as_bytes())), expected);
        // Windows programs like to put a sign before every text, and lines can end in two ways.
        let said = format!("\u{feff}{said}\r\n\r\n");
        assert_eq!(hook(&pc, agent, Some(said.as_bytes())), expected);

        // In another folder there is nothing to say, but it is said in the right form.
        let other = pc.path("user");
        let said = input(agent, other.to_str().unwrap()).to_string();
        assert_eq!(hook(&pc, agent, Some(said.as_bytes())), ["{}"]);
    }
}

/// What Mytopus has written into the file of an agent: the entry that starts the hook.
fn entry(settings: &Value) -> Option<&Value> {
    let inner: Vec<&Value> = match settings {
        Value::Object(all) => all.values().collect(),
        Value::Array(all) => all.iter().collect(),
        _ => return None,
    };
    let is_text = |name: &str| settings.get(name).is_some_and(Value::is_string);
    if ["command", "powershell", "bash"].into_iter().any(is_text) {
        return Some(settings).filter(|entry| entry.to_string().contains("session-start"));
    }
    inner.into_iter().find_map(entry)
}

/// Starts such an entry in the same way as the agent.
fn start(agent: &str, entry: &Value) -> Command {
    let text = |name: &str| entry[name].as_str().map(str::to_owned);
    if agent == "claude-code" {
        let args = entry["args"].as_array().unwrap().iter();
        let mut command = Command::new(text("command").unwrap());
        command.args(args.map(|arg| arg.as_str().unwrap()));
        return command;
    }
    let line = text("command")
        .or(text("powershell"))
        .or(text("bash"))
        .unwrap();
    shell(agent, &line)
}

#[cfg(unix)]
fn shell(_agent: &str, line: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", line]);
    command
}

#[cfg(windows)]
fn shell(agent: &str, line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = match agent {
        "codex" | "antigravity" => Command::new("cmd.exe"),
        _ => Command::new("powershell.exe"),
    };
    match agent {
        "codex" => command.raw_arg(format!("/d /s /c \"{line}\"")),
        // Quoted by somebody who does not know the rules of this shell.
        "antigravity" => command.args(["/c", line]),
        _ => command.args(["-NoProfile", "-NonInteractive", "-Command", line]),
    };
    command
}

/// From the person's click on "connect" to the note in a chat, with the shell of each agent.
#[test]
fn the_commands_in_the_files_of_the_agents_work() {
    let (pc, code) = computer();
    fs::copy(program(), pc.path("program")).unwrap();
    for (agent, file) in AGENTS {
        connect(&pc, agent);
        let settings = fs::read_to_string(pc.path("user").join(file)).unwrap();
        let settings: Value = serde_json::from_str(&settings).unwrap();
        let entry = entry(&settings).unwrap_or_else(|| panic!("{agent}: {settings}"));
        let try_it = || {
            let mut hook = Running::new(pc.prepare(start(agent, entry)));
            hook.write(input(agent, code.to_str().unwrap()).to_string().as_bytes());
            let end = hook.end();
            assert_eq!(end.errors, "", "{agent}: {entry}");
            end.output.concat()
        };
        let mut said = (0..TRIES).map(|_| try_it());
        let output = said.find(|output| !output.is_empty()).unwrap_or_default();
        assert!(
            output.contains("Run the tests first, “always” ✓."),
            "{agent}: {output}"
        );
        assert!(serde_json::from_str::<Value>(&output).unwrap().is_object());
    }
}

#[test]
fn the_folder_can_also_come_from_elsewhere() {
    let (pc, code) = computer();
    connect(&pc, "claude-code");
    let other = pc.path("user");
    let is_work = |variable: Option<&PathBuf>, folder: &PathBuf, input: &[u8]| {
        let command = || {
            let mut command = pc.program(&["hook", "claude-code", "session-start"]);
            command.current_dir(folder);
            if let Some(path) = variable {
                command.env("CLAUDE_PROJECT_DIR", path);
            }
            command
        };
        run(command, Some(input))
            .concat()
            .contains("Run the tests first")
    };
    assert!(!is_work(None, &other, b"{}"));
    assert!(is_work(None, &code, b""));
    assert!(is_work(Some(&code), &other, b"{}"));
    assert!(!is_work(Some(&other), &code, b"{}"));
    // What the agent says counts more.
    let said = input("claude-code", other.to_str().unwrap()).to_string();
    assert!(!is_work(Some(&code), &code, said.as_bytes()));
}

#[test]
fn strange_input_never_disturbs_the_agent() {
    let (pc, code) = computer();
    connect(&pc, "claude-code");
    let good = input("claude-code", code.to_str().unwrap()).to_string();
    let long = format!("{{\"x\": \"{}\", {}", "x".repeat(5 << 20), &good[1..]);
    let deep = "[".repeat(5 << 20);
    for said in [
        &b""[..],
        b"{",
        b"\0\0\0",
        b"\xff\xfe\xfd",
        b"null",
        b"[]",
        br#"{"cwd": 5}"#,
        br#"{"cwd": "\u0000"}"#,
        br#"{"cwd": "../.."}"#,
        long.as_bytes(),
        deep.as_bytes(),
    ] {
        assert_eq!(hook(&pc, "claude-code", Some(said)), ["{}"]);
    }
    // Nobody waits for the end of the input, and also not for its beginning.
    let has_note = || {
        let mut open = Running::new(pc.program(&["hook", "claude-code", "session-start"]));
        // On a busy computer, the program may have given up already.
        open.has_taken(good.as_bytes());
        let end = open.finish();
        assert_eq!((end.code, end.errors.as_str()), (Some(0), ""));
        end.output.concat().contains("Run the tests first")
    };
    assert!((0..TRIES).any(|_| has_note()));
    assert_eq!(hook(&pc, "claude-code", None), ["{}"]);
}

#[test]
fn problems_with_the_brain_never_disturb_the_agent() {
    let nothing = Vec::<String>::new();
    let empty = Computer::new();
    assert_eq!(hook(&empty, "claude-code", Some(b"{}")), nothing);

    let (pc, code) = computer();
    let said = input("claude-code", code.to_str().unwrap()).to_string();
    let ask_it = |agent: &str| hook(&pc, agent, Some(said.as_bytes()));
    // Not connected, not one of ours, or without such a note.
    for agent in ["claude-code", "nobody", "../x", "", AGENT] {
        assert_eq!(ask_it(agent), nothing, "{agent}");
    }
    connect(&pc, "claude-code");
    assert!(
        ask_it("claude-code")
            .concat()
            .contains("Run the tests first")
    );
    let files: Vec<PathBuf> = walk(&pc.path("home"));
    // Another program is busy with the brain, and does not come to an end.
    let is_lock =
        |file: &&PathBuf| file.ends_with("lock") || file.extension() == Some("lock".as_ref());
    let locks: Vec<File> = files
        .iter()
        .filter(is_lock)
        .map(|file| File::open(file).unwrap())
        .collect();
    assert!(!locks.is_empty(), "{files:?}");
    locks.iter().for_each(|lock| lock.lock().unwrap());
    let output = ask_it("claude-code").concat();
    assert!(
        output.is_empty() || output.contains("Run the tests first"),
        "{output}"
    );
    drop(locks);
    // One file after the other is broken.
    for file in files {
        let before = fs::read(&file).unwrap();
        for broken in [&b""[..], b"\xff\0broken", &before[..before.len() / 2]] {
            fs::write(&file, broken).unwrap();
            // Some files are not needed for the note. But nothing else may ever come out.
            let output = ask_it("claude-code").concat();
            let is_note = output.contains("Run the tests first");
            assert!(output.is_empty() || output == "{}" || is_note, "{output}");
        }
        fs::write(&file, before).unwrap();
    }
    assert!(
        ask_it("claude-code")
            .concat()
            .contains("Run the tests first")
    );
}

fn walk(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        match entry.file_type().unwrap().is_dir() {
            true => files.extend(walk(&entry.path())),
            false => files.push(entry.path()),
        }
    }
    files
}
