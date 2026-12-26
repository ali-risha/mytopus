//! Opens the screens in the browser, for computers without the desktop app.

use std::ffi::OsStr;
use std::io::{self, IsTerminal};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::Duration;

use mytopus_app::{Answer, ApiError, App, Code};
use mytopus_core::files;

use crate::page::Page;

/// What agents set for the commands that they run. Terminals of people don't have them.
const AGENTS: [&str; 6] = [
    "CLAUDECODE",
    "CODEX_SANDBOX",
    "CURSOR_AGENT",
    "GEMINI_CLI",
    "OPENCODE",
    "AI_AGENT",
];

/// Whether an agent runs this command, as far as that can be seen.
pub fn is_agent(is_set: impl Fn(&str) -> bool) -> bool {
    AGENTS.iter().any(|name| is_set(name))
}

/// The person says yes or no in these screens. An agent must not open them for itself. That is no
/// wall, because an agent can do whatever the person can. But nothing happens by accident.
fn is_person(has_terminal: bool, is_set: impl Fn(&str) -> bool) -> bool {
    has_terminal && !is_agent(is_set)
}

pub fn run(app: App, open_browser: bool) -> Answer<ExitCode> {
    let has_terminal = io::stdout().is_terminal() && io::stdin().is_terminal();
    if !is_person(has_terminal, |name| std::env::var_os(name).is_some()) {
        let message = "Please open Mytopus yourself, in a terminal window.";
        return Err(ApiError::new(Code::NotAllowed, message).hint(
            "Agents can't do that for you, because this is where you decide what they may do.",
        ));
    }
    let failed = |_| ApiError::new(Code::Internal, "The page can't be opened on this computer.");
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let home = app.places().home.clone();
    let page = Arc::new(Page::new(app));
    page.app().start_working();
    let address = page.address(port);
    if open_browser && open(&address, &home).is_ok() {
        println!("Mytopus opens in your browser. If it doesn't, open this address:");
    } else {
        println!("Open this address in your browser:");
    }
    println!("\n  {address}\n");
    println!("Whoever has this address can see and change everything, so don't share it.");
    if !open_browser {
        println!(
            "From another computer, first run there: ssh -L {port}:127.0.0.1:{port} <this computer>"
        );
    }
    println!("Leave this window open while you use Mytopus. Ctrl+C ends it.");
    page.serve(&listener);
    Ok(ExitCode::SUCCESS)
}

fn start(program: &str, args: &[&OsStr]) -> io::Result<()> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map(|_| ())
}

fn open(address: &str, home: &Path) -> io::Result<()> {
    if cfg!(windows) {
        let how = OsStr::new("url.dll,FileProtocolHandler");
        return start("rundll32.exe", &[how, address.as_ref()]);
    }
    // On other systems everybody on the computer can see how a program was started. So the address
    // goes into a file that only this person can read, and the browser opens this file.
    let file = home.join("open-mytopus.html");
    files::replace(&file, redirect(address).as_bytes())?;
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let started = start(program, &[file.as_os_str()]);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        let _ = files::remove(&file);
    });
    started
}

fn redirect(address: &str) -> String {
    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Mytopus</title>\n\
         <meta http-equiv=\"refresh\" content=\"0;url={address}\">\n\
         <p><a href=\"{address}\">Open Mytopus</a></p>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_do_not_open_the_screens() {
        assert!(is_person(true, |_| false));
        assert!(!is_person(false, |_| false));
        for agent in AGENTS {
            assert!(!is_person(true, |name| name == agent));
        }
    }

    #[test]
    fn the_file_for_the_browser_leads_to_the_address() {
        let text = redirect("http://127.0.0.1:1/#token=ab12");
        assert_eq!(text.matches("http://127.0.0.1:1/#token=ab12").count(), 2);
    }
}
