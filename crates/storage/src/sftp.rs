//! The copy on a server that is reached through SFTP, the file access of SSH. Nearly every Linux
//! server, most network drives and many hosting providers offer it.
//!
//! The work is done by the program `sftp`, see [`openssh`]. Every step is one call with a short
//! list of commands. The program talks to people, not to other programs, so as little as possible
//! is read from its words: the lists of files, which command was the last one, and a few
//! well-known words that help to explain an error.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use mytopus_core::remote::{Remote, RemoteError, RemoteFile, check_name};
use time::{Date, Month, OffsetDateTime};

use crate::folder::{self, Unfinished};
use crate::names::{self, Collector, Entry};
use crate::openssh::{self, Connection, Login};
use crate::program::End;
use crate::trouble::{self, Outcome, Trouble};
use crate::turns::Turns;

/// The program cuts lines after 2,047 bytes, and the rest would become a command of its own.
const MAX_BASE: usize = 700;
/// An unfinished file this old was left behind by a program or computer that stopped. Lists only
/// tell the day reliably.
const LEFT_OVER_DAYS: i64 = 2;
/// How many left-over files to remove at once.
const CLEAN_AT_ONCE: usize = 100;
/// The program repeats every command after these characters.
const ECHO: &str = "sftp> ";

pub(crate) struct Sftp {
    connection: Box<dyn Connection>,
    /// Server, user and folder for messages.
    server: String,
    user: String,
    shown: String,
    /// The chosen folder. `.` is the one in which a login starts.
    base: String,
    /// Our own folder on this computer. The program works in it, and finds files there without a
    /// path.
    state: PathBuf,
    /// Uploads that broke off. They are removed as soon as there is a connection again.
    left_over: Mutex<Vec<String>>,
    /// Folders that were already searched for older left-over files.
    cleaned: Mutex<HashSet<String>>,
    turns: Turns,
}

impl Sftp {
    pub(crate) fn open(
        host: &str,
        port: u16,
        user: &str,
        path: &str,
        key_file: Option<&Path>,
        state_dir: &Path,
    ) -> Result<Sftp, RemoteError> {
        let state = openssh::state_folder(state_dir)?;
        let login = Login::new(host, port, user, key_file, &state)?;
        let (server, user) = (login.server(), login.user().to_string());
        Sftp::with(Box::new(login), server, user, path, state)
    }

    fn with(
        connection: Box<dyn Connection>,
        server: String,
        user: String,
        path: &str,
        state: PathBuf,
    ) -> Result<Sftp, RemoteError> {
        let base = checked_base(path)?;
        // A program that was killed may have left files on their way.
        folder::clean_up(&state, SystemTime::now());
        Ok(Sftp {
            connection,
            shown: match base.strip_prefix("./").unwrap_or(&base) {
                "." => format!("home folder of {user}"),
                path => format!("folder {path}"),
            },
            server,
            user,
            base,
            state,
            left_over: Mutex::default(),
            cleaned: Mutex::default(),
            turns: Turns::default(),
        })
    }

    /// Run commands in the folder in which a login starts.
    fn run(
        &self,
        commands: &[String],
        time: Duration,
        download: Option<&Download>,
    ) -> Result<Report, Trouble> {
        let input = commands.join("\n") + "\n";
        let file_limit = download.map(|download| (download.path.clone(), download.max));
        let finished = self.connection.run(&input, time, file_limit)?;
        let outputs = sections(&finished.printed);
        let is_complete = match finished.end {
            End::Exit(Some(0)) if outputs.len() == commands.len() => true,
            End::Exit(Some(1)) if (1..=commands.len()).contains(&outputs.len()) => false,
            End::Exit(_) if outputs.is_empty() => {
                return Err(self.connection.explain(&finished.complaints));
            }
            // It was already at work, so there was a connection a moment ago.
            End::Exit(_) => return Err(trouble::broke_off(&self.server)),
            End::TooSlow => return Err(trouble::too_slow(&self.server)),
            End::PrintedTooMuch => return Err(names::too_many().into()),
            End::FileTooLarge => {
                let name = download.map_or("", |download| download.name);
                return Err(RemoteError::TooLarge(name.into()).into());
            }
        };
        Ok(Report {
            outputs,
            is_complete,
            complaints: finished.complaints,
        })
    }

    /// Run commands in the chosen folder. Nothing comes back if that folder does not exist.
    fn inside(
        &self,
        commands: &[String],
        time: Duration,
        download: Option<&Download>,
    ) -> Result<Option<Report>, Trouble> {
        let mut all = vec![format!("cd \"{}\"", self.base)];
        all.extend_from_slice(commands);
        let mut report = self.run(&all, time, download)?;
        if !report.is_complete && report.outputs.len() == 1 {
            if report.complaints.contains("No such file") {
                return Ok(None);
            }
            return Err(self.refusal("open files", "Is it really a folder?", &report));
        }
        report.outputs.drain(..1);
        Ok(Some(report))
    }

    /// Change something in the chosen folder. What broken uploads left behind is removed first.
    fn change(&self, commands: &[String], time: Duration) -> Result<Option<Report>, Trouble> {
        let left_over = mem::take(&mut *lock(&self.left_over));
        let remove = left_over.iter().map(|name| format!("-rm {}", at(name)));
        let all: Vec<String> = remove.chain(commands.iter().cloned()).collect();
        let mut result = self.inside(&all, time, None);
        if let Ok(Some(report)) = &mut result {
            let removed = left_over.len().min(report.outputs.len());
            report.outputs.drain(..removed);
        } else {
            lock(&self.left_over).extend(left_over);
        }
        result
    }

    /// Say why a command failed. `what` was not possible, and `hint` helps if we were allowed to
    /// do it.
    fn refusal(&self, what: &str, hint: &str, report: &Report) -> Trouble {
        let (server, user, shown) = (&self.server, &self.user, &self.shown);
        // An existing folder is often answered with a complaint too, but never with this one.
        let error = if report.complaints.contains("Permission denied") {
            format!("the user {user} is not allowed to {what} in the {shown} on {server}")
        } else {
            format!("{server} was not able to {what} in the {shown}. {hint}")
        };
        RemoteError::Other(error).into()
    }

    /// What is in this folder? Nothing comes back if it does not exist.
    ///
    /// The program uses the same words for "there is no such folder" and "you may not look". So a
    /// folder only counts as missing if the folder around it can be listed and does not show it.
    fn folder(&self, folder: &str) -> Result<Option<Vec<Entry>>, Trouble> {
        let mut way = vec![""];
        way.extend(steps(folder));
        let commands: Vec<String> = way.iter().map(|folder| list(folder)).collect();
        let Some(report) = self.inside(&commands, trouble::time_for(0), None)? else {
            return Ok(None);
        };
        let mut lists: Vec<Vec<Entry>> = report
            .outputs
            .iter()
            .zip(&way)
            .map(|(output, folder)| read_list(output, folder))
            .collect();
        let last = lists.pop();
        if report.is_complete {
            return Ok(last);
        }
        let failed = way.get(lists.len()).copied().unwrap_or_default();
        let is_it = |entry: &Entry| {
            matches!(entry, Entry::Folder { .. }) && entry.name() == names::split(failed).1
        };
        if lists.last().is_none_or(|around| around.iter().any(is_it)) {
            return Err(self.refusal(LIST_FILES, TRY_LATER, &report));
        }
        Ok(None)
    }

    /// What is in these folders? Only the first call may name a folder that does not exist.
    fn folders(&self, folders: &[String]) -> Result<Vec<Vec<Entry>>, Trouble> {
        if let [folder] = folders {
            return Ok(vec![self.folder(folder)?.unwrap_or_default()]);
        }
        let commands: Vec<String> = folders.iter().map(|folder| list(folder)).collect();
        let report = self
            .inside(&commands, trouble::time_for(0), None)?
            .ok_or_else(|| self.disappeared())?;
        if !report.is_complete {
            return Err(self.refusal(LIST_FILES, TRY_LATER, &report));
        }
        Ok(report
            .outputs
            .iter()
            .zip(folders)
            .map(|(output, folder)| read_list(output, folder))
            .collect())
    }

    fn disappeared(&self) -> RemoteError {
        RemoteError::Other(format!("the {} on {} disappeared", self.shown, self.server))
    }

    /// Is there something with this name?
    fn exists(&self, name: &str) -> Result<bool, Trouble> {
        let (folder, file) = names::split(name);
        let entries = self.folder(folder)?.unwrap_or_default();
        Ok(entries.iter().any(|entry| entry.name() == file))
    }

    fn download(&self, name: &str, max: u64) -> Result<Vec<u8>, Trouble> {
        let missing = || RemoteError::NotFound(name.into());
        let (local, path) = self.local_file()?;
        let _removed_at_the_end = Unfinished(path.clone());
        let command = format!("get {} {local}", at(name));
        let download = Download { name, path, max };
        let report = self
            .inside(&[command], trouble::time_for(max), Some(&download))?
            .ok_or_else(missing)?;
        if !report.is_complete {
            return Err(if self.exists(name)? {
                self.refusal("read files", TRY_LATER, &report)
            } else {
                missing().into()
            });
        }
        // Its size was checked when the program had ended.
        Ok(fs::read(&download.path).map_err(|_| openssh::no_state(&self.state))?)
    }

    /// Is exactly this content under that name?
    fn holds(&self, name: &str, data: &[u8]) -> bool {
        self.download(name, data.len() as u64)
            .is_ok_and(|found| found == data)
    }

    /// A new name in our own folder on this computer, without and with the path.
    fn local_file(&self) -> Result<(String, PathBuf), RemoteError> {
        let name = names::unfinished_name()?;
        let path = self.state.join(&name);
        Ok((name, path))
    }

    /// Upload a local file to a temporary name next to `name`, and return that name. Nothing
    /// comes back if `name` is already taken. Every try gets a temporary name of its own, so that
    /// the late end of a broken upload can't spoil the next one.
    fn upload(&self, local: &str, size: u64, name: &str) -> Result<Option<String>, Trouble> {
        let (folder, file) = names::split(name);
        let unfinished = names::join(folder, &names::unfinished_name()?);
        // The first time, look at the whole folder, because there may be left-over files.
        let look_around = !lock(&self.cleaned).contains(folder);
        let mut commands: Vec<String> = steps(folder)
            .iter()
            .map(|folder| format!("-mkdir {}", at(folder)))
            .collect();
        commands.push(format!("put -f {local} {}", at(&unfinished)));
        commands.push(format!(
            "-ls -lan {}",
            at(if look_around { folder } else { name })
        ));
        let time = trouble::time_for(size);
        let mut result = self.change(&commands, time);
        if matches!(result, Ok(None)) {
            self.make_base()?;
            result = self.change(&commands, time);
        }
        let report = match result {
            Ok(Some(report)) => report,
            Ok(None) => {
                return Err(RemoteError::Other(format!(
                    "there is no {} on {}, and Mytopus was not able to make it",
                    self.shown, self.server
                ))
                .into());
            }
            Err(trouble) => {
                lock(&self.left_over).push(unfinished);
                return Err(trouble);
            }
        };
        if !report.is_complete {
            // Half a file may be what fills the last free space.
            self.forget(unfinished);
            return Err(self.refusal(SAVE_FILES, "Is there enough space left?", &report));
        }
        let seen: Vec<(Entry, &str)> = report
            .outputs
            .last()
            .into_iter()
            .flat_map(|output| output.lines())
            .filter_map(|line| read_line(line, folder))
            .collect();
        if look_around {
            self.find_left_over(folder, names::split(&unfinished).1, &seen);
        }
        if seen.iter().any(|(entry, _)| entry.name() == file) {
            self.forget(unfinished);
            return Ok(None);
        }
        Ok(Some(unfinished))
    }

    /// Remember files that an interrupted Mytopus left behind days ago, on this or another
    /// computer. The date of the file that we have `just_made` tells what day it is on the server.
    fn find_left_over(&self, folder: &str, just_made: &str, seen: &[(Entry, &str)]) {
        lock(&self.cleaned).insert(folder.to_string());
        let today = OffsetDateTime::now_utc().date();
        let day = |date: &str| read_date(date, today);
        let is_ours = |entry: &Entry| {
            matches!(entry, Entry::File { .. }) && names::is_unfinished(entry.name())
        };
        let made = seen.iter().find(|(entry, _)| entry.name() == just_made);
        let Some(now) = made.and_then(|(_, date)| day(date)) else {
            return;
        };
        let old = seen
            .iter()
            .filter(|(entry, date)| {
                is_ours(entry)
                    && day(date).is_some_and(|then| (now - then).whole_days() >= LEFT_OVER_DAYS)
            })
            .take(CLEAN_AT_ONCE)
            .map(|(entry, _)| names::join(folder, entry.name()));
        lock(&self.left_over).extend(old);
    }

    /// Remove one of our own unfinished files, now or when there is a connection again.
    fn forget(&self, unfinished: String) {
        lock(&self.left_over).push(unfinished);
        let _ = self.change(&[], trouble::time_for(0));
    }

    /// Make the chosen folder, and those around it as far as they are missing.
    fn make_base(&self) -> Result<(), Trouble> {
        let commands: Vec<String> = steps(&self.base)
            .iter()
            .map(|folder| format!("-mkdir \"{folder}\""))
            .collect();
        self.run(&commands, trouble::time_for(0), None).map(|_| ())
    }

    /// Give an uploaded file its real name in one step. `-l` asks for the old way of renaming,
    /// which fails if the name is taken. (The few servers that replace the file anyway are the
    /// reason why [`upload`](Self::upload) looks first.)
    fn rename(&self, from: &str, to: &str, data: &[u8]) -> Result<Outcome, RemoteError> {
        let command = [format!("rename -l {} {}", at(from), at(to))];
        let step = |broke_off: bool| {
            // Time has passed since we looked.
            if broke_off && self.exists(to)? {
                return Ok(Outcome::Taken);
            }
            let report = self
                .change(&command, trouble::time_for(0))?
                .ok_or_else(|| self.disappeared())?;
            if report.is_complete {
                Ok(Outcome::Done)
            } else if self.exists(to)? {
                Ok(Outcome::Taken)
            } else {
                Err(self.refusal(SAVE_FILES, TRY_LATER, &report))
            }
        };
        trouble::settle(step, || self.holds(to, data))
    }
}

const LIST_FILES: &str = "read the list of files";
const SAVE_FILES: &str = "save files";
const TRY_LATER: &str = "Please try again later";

impl Remote for Sftp {
    fn describe(&self) -> String {
        format!("{} on {} (SFTP)", self.shown, self.server)
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        let mut found = Collector::new(prefix)?;
        loop {
            let folders = found.next_folders();
            if folders.is_empty() {
                return Ok(found.finish());
            }
            let lists = trouble::patiently(|| self.folders(&folders))?;
            for (folder, entries) in folders.iter().zip(lists) {
                found.add(folder, entries)?;
            }
        }
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        check_name(name)?;
        trouble::patiently(|| self.download(name, max))
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        check_name(name)?;
        let taken = || RemoteError::AlreadyExists(name.into());
        let _turn = self.turns.wait(name);
        let (local, path) = self.local_file()?;
        let _removed_at_the_end = Unfinished(path.clone());
        write_private(&path, data).map_err(|_| openssh::no_state(&self.state))?;
        let size = data.len() as u64;
        let unfinished =
            trouble::patiently(|| self.upload(&local, size, name))?.ok_or_else(taken)?;
        let outcome = self.rename(&unfinished, name, data);
        if !matches!(outcome, Ok(Outcome::Done)) {
            self.forget(unfinished);
        }
        match outcome? {
            Outcome::Done => Ok(()),
            Outcome::Taken | Outcome::Unsupported => Err(taken()),
        }
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        check_name(name)?;
        let command = [format!("rm {}", at(name))];
        trouble::patiently(|| match self.change(&command, trouble::time_for(0))? {
            Some(report) if !report.is_complete && self.exists(name)? => {
                Err(self.refusal("delete files", TRY_LATER, &report))
            }
            _ => Ok(()),
        })
    }
}

/// Where a download goes, and how large it may get.
struct Download<'a> {
    name: &'a str,
    path: PathBuf,
    max: u64,
}

/// What came out of a list of commands.
struct Report {
    /// What every command printed. If one failed, it is the last one here, because the program
    /// stops there.
    outputs: Vec<String>,
    is_complete: bool,
    /// The errors that the program printed. Never shown to people.
    complaints: String,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The chosen folder as the program needs it: `./Backup/My brain`, `/srv/brain`, or `.` for the
/// folder in which a login starts.
fn checked_base(path: &str) -> Result<String, RemoteError> {
    let path = path.trim();
    let path = match path {
        "~" => "",
        _ => path.strip_prefix("~/").unwrap_or(path),
    };
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !matches!(*part, "" | "."))
        .collect();
    // A quote would end the name inside a command. The program takes the others for placeholders,
    // even in the path of the folder in which it works, and there is no way to tell it otherwise.
    let is_strange = |c: char| c.is_control() || "\"\\*?[]{}".contains(c);
    if path.contains(is_strange) || parts.contains(&"..") {
        return Err(RemoteError::Other(
            "the folder on the server has a name that is not possible here. Please choose one \
             without the characters \" \\ * ? [ ] { } and without two dots as a folder"
                .into(),
        ));
    }
    if path.len() > MAX_BASE {
        return Err(RemoteError::Other(
            "the path of the folder on the server is too long".into(),
        ));
    }
    let start = if path.starts_with('/') { "" } else { "." };
    Ok(match (start, parts.join("/").as_str()) {
        ("", "") => "/".into(),
        (_, "") => ".".into(),
        (_, folders) => format!("{start}/{folders}"),
    })
}

/// A name inside the chosen folder, as the program needs it. A name may start with a hyphen, and
/// without the dot the program would take it for an option.
fn at(name: &str) -> String {
    if name.is_empty() {
        ".".into()
    } else {
        format!("./{name}")
    }
}

/// `deep/er` becomes `deep` and `deep/er`.
fn steps(folder: &str) -> Vec<&str> {
    let ends = folder.match_indices('/').map(|(end, _)| end);
    ends.chain([folder.len()])
        .filter_map(|end| folder.get(..end))
        .filter(|step| !step.is_empty())
        .collect()
}

/// The command that lists one folder, with numbers instead of the names of users.
fn list(folder: &str) -> String {
    format!("ls -ln {}", at(folder))
}

/// Split what the program printed into the output of each command.
fn sections(printed: &str) -> Vec<String> {
    let mut sections: Vec<String> = Vec::new();
    for line in printed.lines() {
        if line.starts_with(ECHO) {
            sections.push(String::new());
        } else if let Some(section) = sections.last_mut() {
            section.push_str(line);
            section.push('\n');
        }
    }
    sections
}

fn read_list(output: &str, folder: &str) -> Vec<Entry> {
    output
        .lines()
        .filter_map(|line| read_line(line, folder))
        .map(|(entry, _)| entry)
        .collect()
}

/// Read a line like `-rw-r--r--    ? 1000     1000          200 Dec 26 04:30 ./packs/1.age`.
/// Returns what it is, and its date. Links and other special things are left out.
fn read_line<'a>(line: &'a str, folder: &str) -> Option<(Entry, &'a str)> {
    let mut rest = line;
    let mut parts = [""; 5];
    for part in &mut parts {
        rest = rest.trim_start();
        (*part, rest) = rest.split_at(rest.find(' ')?);
    }
    let [mode, _, _, _, size] = parts;
    // The name follows the date and begins with the folder that we asked for.
    let (date, name) = rest.split_once(&format!(" {}/", at(folder)))?;
    let name = name.to_string();
    let entry = match mode.chars().next()? {
        // A size that can't be read is too large for everything.
        '-' => Entry::File {
            name,
            size: size.parse().unwrap_or(u64::MAX),
        },
        'd' => Entry::Folder { name },
        _ => return None,
    };
    Some((entry, date))
}

/// Read a date like `Dec 26 04:30` or, if it is older than half a year, `Dec 26  2025`. The day
/// is enough for us, so different time zones don't matter.
fn read_date(text: &str, today: Date) -> Option<Date> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = text.split_whitespace();
    let (month, day, last) = (parts.next()?, parts.next()?, parts.next()?);
    let month = MONTHS.iter().position(|name| *name == month)?;
    let month = Month::try_from(u8::try_from(month + 1).ok()?).ok()?;
    let day = day.parse().ok()?;
    if !last.contains(':') {
        return Date::from_calendar_date(last.parse().ok()?, month, day).ok();
    }
    // The last such day. In another time zone it may already be tomorrow.
    let date = Date::from_calendar_date(today.year(), month, day).ok()?;
    if today.next_day().is_some_and(|tomorrow| date > tomorrow) {
        Date::from_calendar_date(today.year() - 1, month, day).ok()
    } else {
        Some(date)
    }
}

/// Write a new file that only this person can read. The server gets the same permissions.
fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(data)
}

#[cfg(test)]
mod tests;
