//! Opens the screens in the browser, for computers without the desktop app.

use std::ffi::OsStr;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use mytopus_app::{Answer, ApiError, App, Code};
use mytopus_core::files;

use crate::page::{Browser, Page};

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
    // From inside of WSL, the browser is the one of Windows.
    let is_here = open_browser && std::env::var_os("WSL_DISTRO_NAME").is_none();
    let browser = if is_here {
        Browser::Here
    } else {
        Browser::Elsewhere
    };
    let signpost = Arc::new(Signpost::new(&app.places().machine.home));
    let failed = |_| ApiError::new(Code::Internal, "The page can't be opened on this computer.");
    let page = Arc::new(Page::open(app, browser).map_err(failed)?);
    page.app().start_working();
    let server = page.clone();
    let serving = thread::spawn(move || server.serve());
    if !open_browser {
        let port = page.port;
        println!("To open Mytopus from another computer, first run this there:");
        // Somebody else could listen at this port there. Then it is better that nothing works.
        let careful = "-o ExitOnForwardFailure=yes";
        println!("\n  ssh {careful} -L {port}:127.0.0.1:{port} <this computer>\n");
    }
    let open_browser = open_browser && knows_names_below_localhost();
    loop {
        let address = page.address();
        if open_browser && open(&address, &page, &signpost).is_ok() {
            println!("Mytopus opens in your browser. If it doesn't, open this address:");
        } else {
            println!("Open this address in your browser. Safari needs macOS 26 or newer for it:");
        }
        println!("\n  {address}\n");
        println!("It works once, and only for two minutes. Press Enter here for a new one.");
        println!("Leave this window open while you use Mytopus. Ctrl+C ends it.");
        if !matches!(io::stdin().read_line(&mut String::new()), Ok(1..)) {
            break;
        }
    }
    // Nobody can press a key here any more, but the page still works.
    let _ = serving.join();
    Ok(ExitCode::SUCCESS)
}

/// Before macOS 26, Safari asks the network for names below `localhost`. Mostly it finds nothing.
/// But somebody there could answer with a page of their own, and that would get the code in the
/// address. So the person has to choose another browser, all others know these names by themselves.
fn knows_names_below_localhost() -> bool {
    if !cfg!(target_os = "macos") {
        return true;
    }
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output();
    version.is_ok_and(|output| is_new_enough(&String::from_utf8_lossy(&output.stdout)))
}

fn is_new_enough(macos: &str) -> bool {
    let first = macos.trim().split('.').next().unwrap_or_default();
    first.parse::<u32>().is_ok_and(|number| number >= 26)
}

fn start(program: &str, args: &[&OsStr]) -> io::Result<()> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map(|_| ())
}

fn open(address: &str, page: &Arc<Page>, signpost: &Arc<Signpost>) -> io::Result<()> {
    if cfg!(windows) {
        let how = OsStr::new("url.dll,FileProtocolHandler");
        return start("rundll32.exe", &[how, address.as_ref()]);
    }
    let file = signpost.set_up(address)?;
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    start(program, &[file.as_os_str()]).inspect_err(|_| {
        signpost.remove_if(|| true);
    })?;
    let (page, signpost) = (page.clone(), signpost.clone());
    thread::spawn(move || {
        while !signpost.remove_if(|| !page.is_waiting()) {
            thread::sleep(Duration::from_millis(200));
        }
    });
    Ok(())
}

/// A file that leads the browser to the address. On a Mac and on Linux, everybody on the computer
/// can see how a program was started, so the address must not be part of that. Only the person can
/// read this file, and it is gone as soon as the page is open.
///
/// It is in the personal folder and not hidden, because the usual browsers of Ubuntu can't read
/// hidden folders there, and have a folder of their own for temporary files.
///
/// The lock is held while the file changes. So an old address never takes away the file of a new one.
struct Signpost(Mutex<PathBuf>);

impl Signpost {
    /// How each of them begins. The person could have a file of their own with the same name.
    const START: &str = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Mytopus</title>\n\
                         <meta http-equiv=\"refresh\"";

    fn new(personal_folder: &Path) -> Self {
        let signpost = Self(Mutex::new(personal_folder.join("Open Mytopus.html")));
        // The last start could have ended before the browser was there.
        signpost.remove_if(|| true);
        signpost
    }

    fn file(&self) -> MutexGuard<'_, PathBuf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_ours(file: &Path) -> bool {
        let text = files::read(file, 4096).ok().flatten();
        text.is_some_and(|text| text.starts_with(Self::START.as_bytes()))
    }

    fn set_up(&self, address: &str) -> io::Result<PathBuf> {
        let file = self.file();
        if file.exists() && !Self::is_ours(&file) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let text = format!(
            "{} content=\"0;url={address}\">\n<p><a href=\"{address}\">Open Mytopus</a></p>\n",
            Self::START
        );
        files::replace(&file, text.as_bytes())?;
        Ok(file.clone())
    }

    /// Returns whether it was time.
    fn remove_if(&self, is_time: impl Fn() -> bool) -> bool {
        let file = self.file();
        let is_time = is_time();
        if is_time && Self::is_ours(&file) {
            let _ = files::remove(&file);
        }
        is_time
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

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
        let home = tempfile::tempdir().unwrap();
        let signpost = Signpost::new(home.path());
        let first = signpost.set_up("http://127.4.5.6:1/#code=ab12").unwrap();
        let file = signpost.set_up("http://127.4.5.6:1/#code=cd34").unwrap();
        assert_eq!(first, file);
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text.matches("http://127.4.5.6:1/#code=cd34").count(), 2);
        assert!(!text.contains("ab12"));
        // Where the browsers of Ubuntu can read it, but nobody else.
        assert_eq!(file.parent(), Some(home.path()));
        assert!(!file.file_name().unwrap().to_str().unwrap().starts_with('.'));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // It goes when the page is open, and not before.
        assert!(!signpost.remove_if(|| false));
        assert!(file.exists());
        assert!(signpost.remove_if(|| true));
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_that_was_left_over_goes_and_one_of_the_person_stays() {
        let home = tempfile::tempdir().unwrap();
        let file = Signpost::new(home.path()).set_up("http://x").unwrap();
        assert!(file.exists());
        let signpost = Signpost::new(home.path());
        assert!(!file.exists());
        for own in [
            "<title>Mytopus</title> Mine",
            "",
            &"<!doctype html>\n".repeat(999),
        ] {
            fs::write(&file, own).unwrap();
            assert!(signpost.set_up("http://x").is_err());
            assert!(signpost.remove_if(|| true));
            assert_eq!(fs::read_to_string(&file).unwrap(), own);
        }
    }

    #[test]
    fn safari_needs_a_new_macos() {
        for (version, is_fine) in [
            ("26.0\n", true),
            ("27.2.1\n", true),
            ("26\n", true),
            ("15.7.1\n", false),
            ("10.16\n", false),
            ("", false),
            ("x.y\n", false),
        ] {
            assert_eq!(is_new_enough(version), is_fine, "{version}");
        }
    }
}
