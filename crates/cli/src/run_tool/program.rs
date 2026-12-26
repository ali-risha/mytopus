//! A tool that is a program on this computer.
//!
//! The agent talks to the program directly, because it gets our own input and output. We only find
//! it, give it the login, and stay until it ends.
//!
//! No error here repeats the command: a login can be a part of it.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};

use mytopus_app::{Answer, ApiError, Code};

/// What most tools are started with, and what a person has to install to get it.
const STARTERS: [(&str, &str); 12] = [
    ("npx", "Node.js"),
    ("npm", "Node.js"),
    ("node", "Node.js"),
    ("uvx", "uv"),
    ("uv", "uv"),
    ("python", "Python"),
    ("python3", "Python"),
    ("pipx", "pipx"),
    ("docker", "Docker"),
    ("bunx", "Bun"),
    ("bun", "Bun"),
    ("deno", "Deno"),
];

/// Starts the tool called `name`, and ends when it ends.
pub fn run(
    name: &str,
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
) -> Answer<ExitCode> {
    if !is_safe(command) {
        let problem = "is started with a path that depends on the current folder, and there it \
                       could be a wrong program.";
        let hint = "The person can enter the full path of the program in the Mytopus app.";
        let problem = format!("The tool “{name}” {problem}");
        return Err(ApiError::new(Code::Invalid, problem).hint(hint));
    }
    let program = Search::here(env)
        .find(command)
        .ok_or_else(|| missing(name, command))?;
    let mut start = Command::new(&program);
    start.args(args).envs(env);
    #[cfg(windows)]
    if is_script(&program) {
        // The shell that runs such a script takes a line break for the end of the command.
        if args.iter().any(|arg| arg.contains(['\r', '\n'])) {
            return Err(not_started(name, &ErrorKind::InvalidInput.into()));
        }
        // The script starts other programs by their name, and Windows would look for them in the
        // current folder first. In somebody else's project that can be anything.
        start.env("NoDefaultCurrentDirectoryInExePath", "1");
    }
    hand_over(start).map_err(|error| not_started(name, &error))
}

/// Only a name or a full path. Everything between depends on the folder that the agent has open,
/// which can hold the files of strangers.
fn is_safe(command: &str) -> bool {
    let path = Path::new(command);
    let mut parts = path.components();
    let is_name = matches!(parts.next(), Some(Component::Normal(name)) if name == command)
        && parts.next().is_none();
    is_name || path.is_absolute()
}

/// Where programs are looked for. We do that ourselves, because Windows would also look in the
/// current folder, and would not find scripts such as `npx.cmd`.
struct Search {
    folders: Vec<PathBuf>,
    /// The endings a program can have on Windows. Other systems have none.
    endings: Vec<String>,
}

impl Search {
    /// The tool can bring a `PATH` of its own.
    fn here(env: &BTreeMap<String, String>) -> Self {
        let is_path = |name: &str| match cfg!(windows) {
            true => name.eq_ignore_ascii_case("PATH"),
            false => name == "PATH",
        };
        let own = env.iter().find(|(name, _)| is_path(name));
        let own = own.map(|(_, path)| OsString::from(path));
        let folders = own.into_iter().chain(std::env::var_os("PATH"));
        let endings = cfg!(windows).then(|| endings(std::env::var_os("PATHEXT")));
        Self {
            folders: folders.flat_map(|path| full_folders(&path)).collect(),
            endings: endings.unwrap_or_default(),
        }
    }

    fn find(&self, command: &str) -> Option<PathBuf> {
        let path = Path::new(command);
        if path.is_absolute() {
            return self.complete(path);
        }
        let mut folders = self.folders.iter();
        folders.find_map(|folder| self.complete(&folder.join(path)))
    }

    /// The program with this path, which can lack its ending.
    fn complete(&self, path: &Path) -> Option<PathBuf> {
        let has_ending = path.extension().is_some_and(|found| {
            let same = |ending: &String| found.eq_ignore_ascii_case(ending.trim_start_matches('.'));
            self.endings.iter().any(same)
        });
        // On Windows, `npx` without an ending is a script for other systems.
        let exact = (has_ending || self.endings.is_empty()).then(|| path.to_owned());
        let longer = self.endings.iter().map(|ending| {
            let mut longer = path.as_os_str().to_owned();
            longer.push(ending);
            PathBuf::from(longer)
        });
        exact
            .into_iter()
            .chain(longer)
            .find(|path| is_program(path))
    }
}

/// The folders in a `PATH`, without those that depend on the current folder.
fn full_folders(path: &OsStr) -> Vec<PathBuf> {
    let folders = std::env::split_paths(path);
    folders.filter(|folder| folder.is_absolute()).collect()
}

/// The endings from `PATHEXT` that Windows can start directly.
fn endings(list: Option<OsString>) -> Vec<String> {
    let possible = [".com", ".exe", ".bat", ".cmd"];
    let list = list.unwrap_or_default().to_string_lossy().to_lowercase();
    let found = list.split(';').map(str::trim);
    let found: Vec<String> = found
        .filter(|ending| possible.contains(ending))
        .map(str::to_owned)
        .collect();
    if found.is_empty() {
        return possible.map(str::to_owned).to_vec();
    }
    found
}

#[cfg(windows)]
fn is_program(path: &Path) -> bool {
    // Programs from the Microsoft Store are links that can be started, but not opened.
    let info = path.metadata().or_else(|_| path.symlink_metadata());
    info.is_ok_and(|info| info.is_file())
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let info = path.metadata();
    info.is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
fn is_script(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    ending.eq_ignore_ascii_case("cmd") || ending.eq_ignore_ascii_case("bat")
}

/// The program takes our place, so nothing is left between it and the agent.
#[cfg(unix)]
fn hand_over(mut start: Command) -> io::Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    Err(start.exec())
}

/// Starts the program and waits for its end. If somebody ends us, it ends as well.
#[cfg(windows)]
fn hand_over(mut start: Command) -> io::Result<ExitCode> {
    let group = Group::with_us();
    let status = start.spawn()?.wait()?;
    group.let_go();
    // An `ExitCode` only has room for small numbers, and Windows has bigger ones.
    std::process::exit(status.code().unwrap_or(1))
}

/// Everything that we start, including what those programs start themselves. Windows ends the
/// whole group together with us.
#[cfg(windows)]
struct Group(Option<win32job::Job>);

#[cfg(windows)]
impl Group {
    /// If that is not possible, the program still ends when the agent closes its input.
    fn with_us() -> Self {
        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let job = win32job::Job::create_with_limit_info(&limits);
        Self(job.ok().filter(|job| job.assign_current_process().is_ok()))
    }

    /// The program has ended by itself. What it left running on purpose may go on.
    fn let_go(self) {
        if let Some(job) = &self.0 {
            let _ = job.set_extended_limit_info(&win32job::ExtendedLimitInfo::new());
        }
        // Closing it while the limits are still there would end us right now.
        std::mem::forget(self);
    }
}

fn missing(name: &str, command: &str) -> ApiError {
    let stem = Path::new(command).file_stem().unwrap_or_default();
    let starter = STARTERS.iter().find(|(starter, _)| *starter == stem);
    let (problem, hint) = match starter {
        Some((starter, product)) => (
            format!("needs {starter}, which comes with {product}, but it is not on this computer."),
            format!("The person can install {product} and start the agent again."),
        ),
        None => (
            "needs a program that is not on this computer.".to_owned(),
            "The person can see in the Mytopus app which one it is, and install it.".to_owned(),
        ),
    };
    ApiError::new(Code::NotFound, format!("The tool “{name}” {problem}")).hint(hint)
}

fn not_started(name: &str, error: &io::Error) -> ApiError {
    let (problem, hint) = match error.kind() {
        ErrorKind::InvalidInput => (
            "has a sign in its settings that can't be passed on safely.",
            "The person can correct them in the Mytopus app. A line break is a common reason.",
        ),
        ErrorKind::PermissionDenied => (
            "can't be started, because this computer does not allow it.",
            "A virus scanner or the settings of this computer can be the reason.",
        ),
        _ => (
            "can't be started.",
            "The person can check in the Mytopus app whether its program is the right one.",
        ),
    };
    ApiError::new(Code::Internal, format!("The tool “{name}” {problem}")).hint(hint)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A file that can be started.
    fn program(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn search(folders: &[&Path], endings: &[&str]) -> Search {
        Search {
            folders: folders.iter().map(|folder| folder.to_path_buf()).collect(),
            endings: endings.iter().map(|ending| ending.to_string()).collect(),
        }
    }

    #[test]
    fn only_names_and_full_paths_are_safe() {
        let full = if cfg!(windows) { r"C:\x\y.exe" } else { "/x/y" };
        for command in ["npx", "my tool", "x.exe", ".x", full] {
            assert!(is_safe(command), "{command}");
        }
        for command in ["", ".", "..", "./x", "../x", "x/y", "x/", "~/x", "./"] {
            assert!(!is_safe(command), "{command}");
        }
        if cfg!(windows) {
            for command in [r".\x", r"x\y", r"\x", "C:x", "C:", r"C:x\y", r"%APPDATA%\x"] {
                assert!(!is_safe(command), "{command}");
            }
            assert!(is_safe(r"\\server\share\x.exe"));
        }
    }

    #[test]
    fn on_windows_the_ending_counts() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a b"), dir.path().join("ü"));
        for name in [
            "npx",
            "npx.cmd",
            "npx.ps1",
            "tool.v2.exe",
            "both.exe",
            "both.cmd",
        ] {
            program(&a.join(name));
        }
        program(&b.join("npx.exe"));
        program(&b.join("later.exe"));
        fs::create_dir_all(a.join("later.exe")).unwrap();
        let found = |endings: &[&str], command: &str| {
            let path = search(&[&a, &b], endings).find(command)?;
            Some(path.strip_prefix(dir.path()).unwrap().to_owned())
        };
        let endings = [".com", ".exe", ".bat", ".cmd"];
        // The first folder wins, even if the ending comes later in the list.
        assert_eq!(
            found(&endings, "npx"),
            Some(Path::new("a b").join("npx.cmd"))
        );
        assert_eq!(
            found(&endings, "both"),
            Some(Path::new("a b").join("both.exe"))
        );
        let other = [".cmd", ".exe"];
        assert_eq!(
            found(&other, "both"),
            Some(Path::new("a b").join("both.cmd"))
        );
        assert_eq!(
            found(&endings, "npx.exe"),
            Some(Path::new("ü").join("npx.exe"))
        );
        // A dot does not have to begin an ending, and a folder is no program.
        let tool = Some(Path::new("a b").join("tool.v2.exe"));
        assert_eq!(found(&endings, "tool.v2"), tool);
        assert_eq!(
            found(&endings, "later"),
            Some(Path::new("ü").join("later.exe"))
        );
        for command in ["npx.ps1", "missing", "npx.cmd.exe"] {
            assert_eq!(found(&endings, command), None, "{command}");
        }
        // The same for full paths.
        let full = |name: &str| search(&[], &endings).find(a.join(name).to_str().unwrap());
        assert_eq!(full("npx"), Some(a.join("npx.cmd")));
        assert_eq!(full("npx.ps1"), None);
    }

    #[test]
    fn on_other_systems_the_name_is_all() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        program(&b.join("tool"));
        fs::create_dir_all(a.join("tool")).unwrap();
        fs::write(a.join("note"), "x").unwrap();
        let search = search(&[&a, &b], &[]);
        assert_eq!(search.find("tool"), Some(b.join("tool")));
        assert_eq!(search.find("tool.exe"), None);
        // Not everything may be started.
        #[cfg(unix)]
        assert_eq!(search.find("note"), None);
    }

    #[test]
    fn the_current_folder_is_never_searched() {
        let full = if cfg!(windows) { r"C:\x" } else { "/x" };
        let path = std::env::join_paths(["", ".", "bin", full, "..", ""]).unwrap();
        assert_eq!(full_folders(&path), [Path::new(full)]);
        assert_eq!(full_folders(OsStr::new("")), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_tool_can_have_its_own_path() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_str().unwrap().to_owned();
        let name = if cfg!(windows) { "Path" } else { "PATH" };
        let search = Search::here(&BTreeMap::from([(name.to_owned(), folder)]));
        assert_eq!(search.folders.first().unwrap(), dir.path());
        assert_eq!(search.endings.is_empty(), !cfg!(windows));
        // Ours is still there.
        assert_eq!(
            search.folders.len(),
            Search::here(&BTreeMap::new()).folders.len() + 1
        );
    }

    #[test]
    fn endings_that_can_be_started() {
        let all = [".com", ".exe", ".bat", ".cmd"];
        let some = |list: &str| endings(Some(list.into()));
        assert_eq!(some(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.MSC;.PY"), all);
        assert_eq!(some(".CMD; .exe ;;x"), [".cmd", ".exe"]);
        assert_eq!(some(""), all);
        assert_eq!(some(".PS1"), all);
        assert_eq!(endings(None), all);
    }

    #[test]
    fn errors_help_and_never_show_the_command() {
        let login = "s".repeat(20);
        let error = missing("search", &format!("{login}.exe"));
        let text = format!("{} {}", error.message, error.hint.unwrap());
        assert!(
            text.contains("“search”") && !text.contains(&login),
            "{text}"
        );
        for command in ["npx", "npx.cmd"] {
            let error = missing("search", command);
            assert!(error.message.contains("npx"), "{}", error.message);
            assert!(error.hint.unwrap().contains("install Node.js"));
        }
        let error = io::Error::new(ErrorKind::InvalidInput, login.clone());
        let error = not_started("search", &error);
        assert!(error.message.contains("safely"));
        assert!(!format!("{} {:?}", error.message, error.hint).contains(&login));

        let refused = run("search", "./x", &[], &BTreeMap::new()).unwrap_err();
        assert!(refused.message.contains("current folder"));
    }
}
