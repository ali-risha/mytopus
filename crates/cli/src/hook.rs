//! A note for the start of a chat: the rules, the open tasks and the last handoff.
//!
//! The agent starts this program and waits for it, so it must never be in the way. Whatever goes
//! wrong, it prints nothing, reports no error, and ends in less than three seconds.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use mytopus_agents::connectors::hook_output;
use serde_json::Value;

use crate::mcp::folder;

const MAX_INPUT: u64 = 1 << 20;
/// How long we wait for what the agent says about the chat.
const TIME_FOR_INPUT: Duration = Duration::from_millis(1_000);
/// Whoever has no note after this time does without. The input is part of it. Together with the
/// start and the end of the program, less than three seconds have to be enough.
const TIME_FOR_NOTE: Duration = Duration::from_millis(2_000);
/// How long the agent has to take the note.
const TIME_TO_PRINT: Duration = Duration::from_millis(300);

pub fn session_start(agent: &str) -> ExitCode {
    // Not even a mistake of ours may show up in the chat.
    std::panic::set_hook(Box::new(|_| {}));
    let agent = agent.to_owned();
    if let Some(Some(text)) = in_time(TIME_FOR_NOTE, move || note(&agent)) {
        in_time(TIME_TO_PRINT, move || {
            let mut out = io::stdout().lock();
            writeln!(out, "{text}").and_then(|()| out.flush())
        });
    }
    ExitCode::SUCCESS
}

/// Does the work in a thread of its own, and goes on without it when it takes too long. A disk or
/// a keychain that hangs can't be stopped in any other way.
fn in_time<T: Send + 'static>(
    time: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (done, result) = mpsc::channel();
    let work = move || done.send(work());
    thread::Builder::new().spawn(work).ok()?;
    result.recv_timeout(time).ok()
}

/// What to print, in the form that this agent understands.
fn note(agent: &str) -> Option<String> {
    let folder = input().as_ref().and_then(folder_of).or_else(project);
    let folder = folder.or_else(|| std::env::current_dir().ok());
    let app = crate::app().ok()?;
    let note = app.session(agent, None, folder).start_note().ok()?;
    hook_output(agent, &note)
}

/// What the agent says about the chat.
fn input() -> Option<Value> {
    let (found, input) = mpsc::channel();
    let read = move || take_all(io::stdin().lock(), found);
    thread::Builder::new().spawn(read).ok()?;
    input.recv_timeout(TIME_FOR_INPUT).ok()
}

/// Says what it has found as soon as it is there, but that there is nothing only at the end.
fn take_all(mut from: impl Read, found: mpsc::Sender<Value>) {
    if let Some(value) = read_json(&mut from) {
        let _ = found.send(value);
    }
    // An agent can get into trouble if nobody takes the rest of what it writes. After nonsense that
    // can be much, so the program only goes on after it.
    let _ = io::copy(&mut from, &mut io::sink());
    drop(found);
}

/// Reads one JSON object, without waiting for the end of the input: not every agent closes it.
fn read_json(input: impl Read) -> Option<Value> {
    let mut input = BufReader::new(input.take(MAX_INPUT));
    // Some programs on Windows put this sign before every text.
    if input.fill_buf().ok()?.starts_with("\u{feff}".as_bytes()) {
        input.consume('\u{feff}'.len_utf8());
    }
    let mut values = serde_json::Deserializer::from_reader(input).into_iter();
    values.next()?.ok()
}

/// Claude Code and Cursor also have the folder in this variable, in case their text is not there.
fn project() -> Option<PathBuf> {
    folder::read(&std::env::var("CLAUDE_PROJECT_DIR").ok()?)
}

/// The folder of the chat. Most agents call it `cwd`. Cursor and Antigravity have a list instead,
/// because a window can have several folders.
fn folder_of(input: &Value) -> Option<PathBuf> {
    let lists = ["workspace_roots", "workspacePaths"].iter();
    let lists = lists.filter_map(|name| input.get(name)?.as_array());
    let all = input.get("cwd").into_iter().chain(lists.flatten());
    all.filter_map(Value::as_str).find_map(folder::read)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::mpsc::TryRecvError;
    use std::time::Instant;

    use serde_json::json;

    use super::*;

    #[test]
    fn the_folder_comes_from_what_the_agent_says() {
        let (a, b) = if cfg!(windows) {
            (r"C:\My Work\a", r"C:\b")
        } else {
            ("/My Work/a", "/b")
        };
        for (input, folder) in [
            (
                json!({"cwd": a, "session_id": "1", "source": "startup"}),
                Some(a),
            ),
            (json!({"workspace_roots": [a, b]}), Some(a)),
            (json!({"cwd": "", "workspacePaths": [b, a]}), Some(b)),
            (json!({"cwd": a, "workspace_roots": [b]}), Some(a)),
            (
                json!({"cwd": "relative", "workspacePaths": [5, "", b]}),
                Some(b),
            ),
            (json!({"cwd": 5, "workspace_roots": a}), None),
            (json!({}), None),
            (json!([a]), None),
            (json!(null), None),
        ] {
            assert_eq!(folder_of(&input), folder.map(PathBuf::from), "{input}");
        }
    }

    #[test]
    fn the_input_does_not_have_to_end() {
        /// Gives the text, and would then wait for ever.
        struct Open(&'static [u8]);
        impl Read for Open {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                assert!(!self.0.is_empty(), "waits for more than one object");
                let taken = self.0.read(buf)?;
                Ok(taken)
            }
        }
        for text in [
            "{\"cwd\":\"x\"}",
            "{\"cwd\":\"x\"}\n",
            "\u{feff} {\"cwd\":\"x\"}{",
        ] {
            let found = read_json(Open(text.as_bytes()));
            assert_eq!(found, Some(json!({"cwd": "x"})), "{text}");
        }
    }

    #[test]
    fn broken_input_is_no_input() {
        let long = format!("{{\"cwd\":\"{}\"}}", "x".repeat(1 << 20));
        let deep = "[".repeat(100_000);
        for text in ["", "\u{feff}", "{", "nonsense", "{\"cwd\":}", &long, &deep] {
            assert_eq!(read_json(text.as_bytes()), None);
        }
        assert_eq!(read_json(&b"{\"cwd\":\"\xff\"}"[..]), None);
    }

    #[test]
    fn nonsense_is_taken_to_its_end() {
        /// Notices whether somebody was told something before everything was taken.
        struct Nonsense<'a>(&'a Cell<usize>, &'a mpsc::Receiver<Value>);
        impl Read for Nonsense<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                assert_eq!(self.1.try_recv(), Err(TryRecvError::Empty));
                if self.0.get() == 0 {
                    return Ok(0);
                }
                self.0.set(self.0.get() - 1);
                buf[0] = b'[';
                Ok(1)
            }
        }
        // It is clear after 128 of them that this is no input.
        let left = Cell::new(200);
        let (found, input) = mpsc::channel();
        take_all(Nonsense(&left, &input), found);
        assert_eq!(left.get(), 0);
        assert_eq!(input.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn nothing_takes_longer_than_it_may() {
        assert_eq!(in_time(Duration::from_secs(20), || 5), Some(5));
        let start = Instant::now();
        let slow = || thread::sleep(Duration::from_secs(20));
        assert_eq!(in_time(Duration::from_millis(50), slow), None);
        assert!(start.elapsed() < Duration::from_secs(10));
        let all = TIME_FOR_NOTE + TIME_TO_PRINT;
        assert!(TIME_FOR_INPUT < TIME_FOR_NOTE && all < Duration::from_secs(3));
    }
}
