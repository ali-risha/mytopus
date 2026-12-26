//! The program as a person or another program starts it, always with temporary folders.

use std::path::Path;
use std::process::{Command, Output, Stdio};

/// What agents set for the commands that they run. An agent can also be the one who runs these tests.
const AGENTS: [&str; 6] = [
    "CLAUDECODE",
    "CODEX_SANDBOX",
    "CURSOR_AGENT",
    "GEMINI_CLI",
    "OPENCODE",
    "AI_AGENT",
];

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mytopus"));
    command
        .args(args)
        .env("MYTOPUS_USER_HOME", dir.join("user"))
        .env("MYTOPUS_HOME", dir.join("home"))
        .env("MYTOPUS_BRAIN", dir.join("brain"))
        .env("MYTOPUS_KEYSTORE", "file")
        .stdin(Stdio::null());
    for name in AGENTS {
        command.env_remove(name);
    }
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

/// Older agents start the program for their start note without its arguments. Everything it
/// printed would come into the chat.
#[test]
fn without_arguments_and_without_a_person_it_says_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(dir.path(), &[]);
    assert!(output.status.success());
    assert_eq!((output.stdout, output.stderr), (vec![], vec![]));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

/// Only the person decides which agents know something.
#[test]
fn an_agent_does_not_take_mytopus_out_of_the_files() {
    let dir = tempfile::tempdir().unwrap();
    for agent in AGENTS {
        let mut command = command(dir.path(), &["disconnect", "--all"]);
        let output = command.env(agent, "1").output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{agent}");
        assert!(output.stdout.is_empty(), "{agent}");
        assert!(text(&output.stderr).contains("Please do this yourself"));
    }
}

#[test]
fn before_there_is_a_brain() {
    let dir = tempfile::tempdir().unwrap();
    let status = run(dir.path(), &["status"]);
    assert!(status.status.success());
    assert!(text(&status.stdout).contains("Nothing is set up here yet."));

    // The uninstaller starts this one, also if somebody never used the app.
    assert!(run(dir.path(), &["disconnect", "--all"]).status.success());
    let forgot = run(dir.path(), &["disconnect"]);
    assert!(!forgot.status.success() && text(&forgot.stderr).contains("--all"));

    // Only a person can open the page on which things are approved.
    let page = run(dir.path(), &["ui"]);
    assert!(!page.status.success() && page.stdout.is_empty());
    assert!(text(&page.stderr).contains("Please open Mytopus yourself"));
    assert_eq!(
        dir.path().read_dir().unwrap().count(),
        0,
        "nothing was left behind"
    );
}
