//! A way into the page for the tests. It is only in builds for developers: `main.rs` leaves this file
//! out of the finished app.
//!
//! The program that started the app can write JavaScript to it, and reads what comes out of it. Each
//! request is one line, a text in JSON, and so is each answer. No other program can use this way,
//! because it needs no port and no file.

use std::env;
use std::io::{self, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime, WebviewWindowBuilder};

use crate::window::MAIN;

/// So an answer can't be mistaken for something else that a library writes.
const ANSWER: &str = "the page says ";
/// Longer than any question of the tests takes, if the page does not hang.
const PATIENCE: Duration = Duration::from_secs(5);

/// Collects what a developer would see in the console of the page.
const COLLECT_PROBLEMS: &str = "
window.problems = [];
for (const kind of ['error', 'warn']) {
  const usual = console[kind];
  console[kind] = (...words) => { problems.push(words.join(' ')); usual.apply(console, words); };
}
addEventListener('error', (event) => {
  problems.push(event.message ?? `not loaded: ${event.target.src ?? event.target.href}`);
}, true);
addEventListener('unhandledrejection', (event) => problems.push(`not handled: ${event.reason}`));
addEventListener('securitypolicyviolation', (event) => {
  problems.push(`refused: ${event.effectiveDirective} ${event.blockedURI}`);
});";

fn is_open() -> bool {
    env::var_os("MYTOPUS_TEST_DOOR").is_some()
}

pub fn open(app: &AppHandle) {
    if !is_open() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            let answer = ask_the_page(&app, &line).unwrap_or_else(|| "null".into());
            if writeln!(io::stdout(), "{ANSWER}{answer}").is_err() {
                return;
            }
        }
    });
}

pub fn collect_problems<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    if is_open() {
        builder.initialization_script(COLLECT_PROBLEMS)
    } else {
        builder
    }
}

/// `None` if there is no page, or if it does not answer.
fn ask_the_page(app: &AppHandle, line: &str) -> Option<String> {
    let source: String = serde_json::from_str(line).ok()?;
    let (say, hear) = mpsc::channel();
    app.get_webview_window(MAIN)?
        .eval_with_callback(source, move |answer| {
            // Nobody waits any more if this came too late.
            let _ = say.send(answer);
        })
        .ok()?;
    let answer = hear.recv_timeout(PATIENCE).ok()?;
    (!answer.is_empty()).then_some(answer)
}
