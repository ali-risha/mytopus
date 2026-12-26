//! Starts the start note the way the agents do, from folders with all kinds of names.
//!
//! This test is a program of its own, because it also stands in for Mytopus: copied into such a
//! folder, it prints the arguments that arrive.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mytopus_agents::connectors::{all, hook_output};
use mytopus_agents::{Connector, Machine, Os, Record, Wanted};
use serde_json::{Map, Value};

const NAMES: &[&str] = &[
    "plain",
    "My Apps",
    "two  spaces",
    "a&b",
    "a & b",
    "a^b",
    "Program Files (x86)",
    "a@b",
    "a;b,c=d",
    "it's",
    "‘x’ “y”",
    "100%",
    "%PATH%",
    "!a! b",
    "$HOME $(x) `y`",
    "Zoë 语 😀",
    "مجلد",
    "-c",
    "#1 ~",
    "[x] {y}",
    #[cfg(unix)]
    "\"x\" \\ * ? < > |",
    #[cfg(unix)]
    "two\nlines",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.last().is_some_and(|last| last == "session-start") {
        println!("{}", args.join("\n"));
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    // A few at a time, because each of them starts several shells.
    for names in NAMES.chunks(5) {
        std::thread::scope(|scope| {
            for name in names {
                scope.spawn(move || check(&root.join(name)));
            }
        });
    }
    println!("the start note works in {} folders", NAMES.len());
}

fn check(folder: &Path) {
    fs::create_dir(folder).unwrap();
    let program = folder.join(format!("mytopus{}", std::env::consts::EXE_SUFFIX));
    let own = std::env::current_exe().unwrap();
    // A second name for the same file is enough, where the system can do that.
    fs::hard_link(&own, &program)
        .or_else(|_| fs::copy(&own, &program).map(|_| ()))
        .unwrap();
    for connector in all() {
        let id = connector.id();
        if hook_output(id, "x").is_none() {
            continue;
        }
        let entry = entry_for(connector.as_ref(), folder, &program);
        // `cmd.exe` replaces %NAME% wherever it stands, so there is no safe way to write it.
        let in_cmd = cfg!(windows) && matches!(id, "codex" | "antigravity");
        let is_left_out = in_cmd && folder.to_str().unwrap().contains('%');
        assert_eq!(entry.is_none(), is_left_out, "{id} in {folder:?}");
        for mut command in entry.iter().flat_map(|entry| ways_to_start(id, entry)) {
            let output = command.output().unwrap();
            let printed = String::from_utf8_lossy(&output.stdout);
            let arrived: Vec<&str> = printed.lines().collect();
            assert_eq!(
                arrived,
                ["hook", id, "session-start"],
                "{command:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.status.success());
        }
    }
}

/// What Mytopus writes into the agent's settings to be started. `None` if it leaves that out.
fn entry_for(agent: &dyn Connector, home: &Path, program: &Path) -> Option<Map<String, Value>> {
    fn command(value: &Value) -> Option<Map<String, Value>> {
        let is_ours = |value: &Value| match value {
            Value::String(line) => line.ends_with("session-start"),
            Value::Array(args) => args.last() == Some(&"session-start".into()),
            _ => false,
        };
        match value {
            Value::Object(fields) if fields.values().any(is_ours) => Some(fields.clone()),
            Value::Object(fields) => fields.values().find_map(command),
            Value::Array(items) => items.iter().find_map(command),
            _ => None,
        }
    }
    let machine = Machine {
        os: if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        },
        home: home.to_owned(),
        vars: BTreeMap::new(),
    };
    let wanted = Wanted {
        program: program.to_owned(),
        text: String::new(),
        skills: Vec::new(),
        tools: Vec::new(),
        hooks: true,
        files: BTreeMap::new(),
    };
    let plan = agent.plan(&machine, &wanted, &Record::default()).unwrap();
    let files = plan.changes.iter().filter_map(|change| {
        let data = change.after.as_deref()?;
        serde_json::from_slice(data).ok()
    });
    let entry = files.filter_map(|file: Value| command(&file)).next();
    assert_eq!(entry.is_none(), plan.notes.len() == 1);
    entry
}

/// The agent starts the entry in one of these ways, as far as its documentation or source says.
fn ways_to_start(id: &str, entry: &Map<String, Value>) -> Vec<Command> {
    let text = |name: &str| entry.get(name).and_then(Value::as_str);
    if let Some(args) = entry.get("args").and_then(Value::as_array) {
        let mut command = Command::new(PathBuf::from(text("command").unwrap()));
        command.args(args.iter().filter_map(Value::as_str));
        return vec![command];
    }
    let line = ["command", "powershell", "bash"].into_iter().find_map(text);
    shells(id, line.unwrap())
}

#[cfg(unix)]
fn shells(_id: &str, line: &str) -> Vec<Command> {
    let mut command = Command::new("sh");
    command.args(["-c", line]);
    vec![command]
}

#[cfg(windows)]
fn shells(id: &str, line: &str) -> Vec<Command> {
    use std::os::windows::process::CommandExt;
    let cmd = |start: &str, line: &str| {
        let mut command = Command::new("cmd.exe");
        command.raw_arg(format!("{start} {line}"));
        command
    };
    let quoted = format!("\"{line}\"");
    match id {
        "codex" => vec![cmd("/C", &quoted), cmd("/D /S /C", &quoted)],
        // Nobody says how the line gets there, so every usual way has to work.
        "antigravity" => vec![
            cmd("/C", &quoted),
            cmd("/D /S /C", &quoted),
            cmd("/C", line),
            cmd("/D /C", line),
        ],
        _ => {
            let mut command = Command::new("powershell.exe");
            command.args(["-NoProfile", "-NonInteractive", "-Command", line]);
            vec![command]
        }
    }
}
