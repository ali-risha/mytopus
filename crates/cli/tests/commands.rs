//! The program as a person or another program starts it, always with temporary folders.

use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(dir: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mytopus"));
    command
        .args(args)
        .env("MYTOPUS_USER_HOME", dir.join("user"))
        .env("MYTOPUS_HOME", dir.join("home"))
        .env("MYTOPUS_BRAIN", dir.join("brain"))
        .env("MYTOPUS_KEYSTORE", "file")
        .stdin(Stdio::null());
    command.output().unwrap()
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
