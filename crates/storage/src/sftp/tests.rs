//! A pretended server, so that these tests run everywhere and things can go wrong at every moment.
//!
//! It plays the program `sftp` together with a server. What it prints was copied from the real
//! program (OpenSSH 9.5 and 10.6) with the servers of OpenSSH and of rclone.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::Arc;

use tempfile::TempDir;

use super::*;
use crate::program::Finished;

#[path = "../../tests/storage/contract.rs"]
mod contract;

use contract::{Race, file, files_below, noise};

/// Where a login starts.
const HOME: &str = "/home/anna";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    OpenSsh,
    /// Renaming replaces an existing file here, against the rules of SFTP.
    Rclone,
}

/// What goes wrong at a command.
#[derive(Clone, Copy)]
enum Fault {
    /// Nobody answers, so there is no connection at all.
    Nobody,
    /// The connection breaks before the command.
    Before,
    /// It breaks in the middle of moving a file.
    Half,
    /// It breaks after the command, so nobody hears that it worked.
    After,
    /// Another computer makes this file, and then the connection breaks.
    Meanwhile(&'static str, &'static [u8]),
    /// The command fails with this complaint.
    Refused(&'static str),
    /// The command prints this and does nothing else.
    Prints(&'static str),
    /// The program has to be stopped.
    Stopped(End),
}

#[derive(Default)]
struct World {
    /// Whole paths and contents. A folder has no content.
    things: BTreeMap<String, Option<Vec<u8>>>,
    /// Dates of things that were not made today.
    dates: BTreeMap<String, String>,
    /// The beginning of a command, and what goes wrong there. Everything happens only once.
    faults: Vec<(&'static str, Fault)>,
    asked: Vec<String>,
}

#[derive(Clone)]
struct Server {
    kind: Kind,
    world: Arc<Mutex<World>>,
    state: Arc<TempDir>,
}

impl Server {
    fn start(kind: Kind) -> Server {
        let mut world = World::default();
        for folder in ["/", "/home", HOME] {
            world.things.insert(folder.into(), None);
        }
        Server {
            kind,
            world: Arc::new(Mutex::new(world)),
            state: Arc::new(tempfile::tempdir().unwrap()),
        }
    }

    fn open(&self, path: &str) -> Sftp {
        let state = self.state.path().to_path_buf();
        let connection = Box::new(self.clone());
        Sftp::with(connection, "nas.example".into(), "anna".into(), path, state).unwrap()
    }

    fn plan(&self, command: &'static str, fault: Fault) {
        lock(&self.world).faults.push((command, fault));
    }

    fn assert_nothing_planned(&self) {
        assert!(lock(&self.world).faults.is_empty());
    }

    fn add(&self, path: &str, data: &[u8]) {
        lock(&self.world)
            .things
            .insert(path.into(), Some(data.into()));
    }

    fn files(&self) -> Vec<String> {
        let world = lock(&self.world);
        let files = world.things.iter().filter(|(_, data)| data.is_some());
        files.map(|(path, _)| path.clone()).collect()
    }

    fn folders(&self) -> usize {
        let world = lock(&self.world);
        world.things.values().filter(|data| data.is_none()).count()
    }

    fn carry_out(
        &self,
        world: &mut World,
        here: &mut String,
        command: &str,
        half: bool,
        max: Option<u64>,
    ) -> Result<String, String> {
        let words = words(command);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let is_folder = |world: &World, path: &str| matches!(world.things.get(path), Some(None));
        let part = |data: &[u8]| data[..if half { data.len() / 2 } else { data.len() }].to_vec();
        match words[..] {
            ["cd", path] => {
                let path = whole(here, path);
                match world.things.get(&path) {
                    None => return Err("stat remote: No such file or directory".into()),
                    Some(Some(_)) => {
                        return Err(format!(
                            "Can't change directory: \"{path}\" is not a directory"
                        ));
                    }
                    Some(None) => *here = path,
                }
            }
            ["ls", flags @ ("-ln" | "-lan"), asked] => {
                return world.list(&whole(here, asked), asked, flags == "-lan");
            }
            ["mkdir", path] => {
                let path = whole(here, path);
                let complaint = |why: &str| Err(format!("remote mkdir \"{path}\": {why}"));
                if world.things.contains_key(&path) {
                    return match self.kind {
                        Kind::OpenSsh => complaint("Failure"),
                        Kind::Rclone => Ok(String::new()),
                    };
                }
                if !is_folder(world, around(&path)) {
                    return complaint("No such file or directory");
                }
                world.things.insert(path, None);
            }
            ["put", "-f", local, remote] => {
                let path = whole(here, remote);
                if !is_folder(world, around(&path)) {
                    return Err(format!("remote open \"{path}\": No such file or directory"));
                }
                let data = fs::read(self.state.path().join(local)).unwrap();
                world.things.insert(path, Some(part(&data)));
            }
            ["get", remote, local] => {
                let path = whole(here, remote);
                let Some(Some(data)) = world.things.get(&path) else {
                    return Err(format!("File \"{path}\" not found."));
                };
                let mut data = part(data);
                if let Some(max) = max {
                    data.truncate(usize::try_from(max).unwrap_or(usize::MAX).saturating_add(1));
                }
                fs::write(self.state.path().join(local), data).unwrap();
            }
            ["rename", "-l", from, to] => {
                let (from, to) = (whole(here, from), whole(here, to));
                let complaint =
                    |why: &str| Err(format!("remote rename \"{from}\" to \"{to}\": {why}"));
                if !world.things.contains_key(&from) {
                    return complaint("No such file or directory");
                }
                if world.things.contains_key(&to) && self.kind == Kind::OpenSsh {
                    return complaint("Failure");
                }
                let thing = world.things.remove(&from).unwrap();
                world.things.insert(to, thing);
            }
            ["rm", path] => {
                let path = whole(here, path);
                let complaint = |why: &str| Err(format!("remote delete \"{path}\": {why}"));
                match world.things.get(&path) {
                    None => return complaint("No such file or directory"),
                    Some(None) => return complaint("Failure"),
                    Some(Some(_)) => world.things.remove(&path),
                };
            }
            _ => panic!("a command that nobody has measured: {command}"),
        }
        Ok(String::new())
    }
}

impl World {
    fn list(&self, path: &str, asked: &str, all: bool) -> Result<String, String> {
        let line = |path: &str, name: &str| {
            let today = text(OffsetDateTime::now_utc().date());
            let date = self.dates.get(path).unwrap_or(&today);
            let (mode, size) = match &self.things[path] {
                Some(data) => ("-rw-r--r--", data.len()),
                None => ("drwxr-xr-x", 0),
            };
            format!("{mode}    ? 1000     1000     {size:>8} {date} {name}\r\n")
        };
        match self.things.get(path) {
            None => Err(format!("Can't ls: \"{path}\" not found")),
            Some(Some(_)) => Ok(line(path, asked)),
            Some(None) => {
                let mut lines = String::new();
                if all {
                    lines += &line(path, &format!("{asked}/."));
                    lines += &line(around(path), &format!("{asked}/.."));
                }
                for inside in self.things.keys() {
                    let name = inside.rsplit('/').next().unwrap();
                    let is_shown = all || !name.starts_with('.');
                    if inside != "/" && around(inside) == path && is_shown {
                        lines += &line(inside, &format!("{asked}/{name}"));
                    }
                }
                Ok(lines)
            }
        }
    }

    fn fault_at(&mut self, command: &str) -> Option<Fault> {
        let at = |(start, _): &(&str, Fault)| command.starts_with(start);
        let n = self.faults.iter().position(at)?;
        Some(self.faults.remove(n).1)
    }
}

impl Connection for Server {
    fn run(
        &self,
        commands: &str,
        _: Duration,
        file_limit: Option<(PathBuf, u64)>,
    ) -> Result<Finished, Trouble> {
        const BROKEN: End = End::Exit(Some(255));
        let mut world = lock(&self.world);
        let mut here = HOME.to_string();
        let mut finished = Finished {
            end: End::Exit(Some(0)),
            printed: String::new(),
            complaints: String::new(),
        };
        let max = file_limit.as_ref().map(|(_, max)| *max);
        for line in commands.lines() {
            assert!(line.len() < 2_000, "the program would cut this line");
            world.asked.push(line.into());
            finished.printed += &format!("{ECHO}{line}\r\n");
            let command = line.strip_prefix('-').unwrap_or(line);
            let fault = world.fault_at(command);
            let result = match fault {
                Some(Fault::Nobody) => {
                    finished.end = BROKEN;
                    finished.printed.clear();
                    break;
                }
                Some(Fault::Before) => {
                    finished.end = BROKEN;
                    break;
                }
                Some(Fault::Meanwhile(path, data)) => {
                    world.things.insert(path.into(), Some(data.into()));
                    finished.end = BROKEN;
                    break;
                }
                Some(Fault::Stopped(end)) => {
                    finished.end = end;
                    break;
                }
                Some(Fault::Refused(complaint)) => Err(complaint.into()),
                Some(Fault::Prints(text)) => Ok(text.into()),
                Some(Fault::Half) => self.carry_out(&mut world, &mut here, command, true, max),
                Some(Fault::After) | None => {
                    self.carry_out(&mut world, &mut here, command, false, max)
                }
            };
            if matches!(fault, Some(Fault::Half | Fault::After)) {
                finished.end = BROKEN;
                break;
            }
            match result {
                Ok(text) => finished.printed += &text,
                Err(complaint) => {
                    finished.complaints += &format!("{complaint}\r\n");
                    if command == line {
                        finished.end = End::Exit(Some(1));
                        break;
                    }
                }
            }
        }
        if let Some((path, max)) = file_limit
            && fs::metadata(path).is_ok_and(|found| found.len() > max)
        {
            finished.end = End::FileTooLarge;
        }
        Ok(finished)
    }

    /// Only asked if there was no connection at all.
    fn explain(&self, _: &str) -> Trouble {
        trouble::nobody_there("nas.example").into()
    }
}

/// Split a command like the real program. Only quoted words may have spaces.
fn words(command: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in command.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => words.push(String::new()),
            _ => words.last_mut().unwrap().push(c),
        }
    }
    words
}

fn whole(here: &str, path: &str) -> String {
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("{here}/{path}")
    };
    let parts = path.split('/').filter(|part| !matches!(*part, "" | "."));
    format!("/{}", parts.collect::<Vec<_>>().join("/"))
}

fn around(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((folder, _)) => folder,
    }
}

/// A date of the last half year as the program prints it.
fn text(date: Date) -> String {
    let month = date.month().to_string();
    format!("{} {:>2} 05:22", &month[..3], date.day())
}

#[test]
fn follows_the_contract() {
    for (kind, race) in [
        (Kind::OpenSsh, Race::TwoComputers),
        (Kind::Rclone, Race::OneProgram),
    ] {
        for path in ["", "Backup/Anna's brain é #1", "/srv/brain"] {
            let server = Server::start(kind);
            contract::run(&|| Box::new(server.open(path)), race);
            assert!(server.files().is_empty());
            let left = fs::read_dir(server.state.path()).unwrap().count();
            assert_eq!(left, 0, "no file on its way may stay behind");
        }
    }
}

/// The server program of OpenSSH itself, started without a network and a login.
struct RealServer {
    program: OsString,
    folder: PathBuf,
}

impl Connection for RealServer {
    fn run(
        &self,
        commands: &str,
        time: Duration,
        file_limit: Option<(PathBuf, u64)>,
    ) -> Result<Finished, Trouble> {
        let args = ["-b".into(), "-".into(), "-D".into(), self.program.clone()];
        let finished = openssh::start("sftp", &args, &self.folder, commands, time, file_limit)?;
        Ok(finished)
    }

    fn explain(&self, complaints: &str) -> Trouble {
        panic!("{complaints}")
    }
}

/// Only runs if the variable `MYTOPUS_TEST_SFTP_SERVER` holds the path of the program. See the
/// README.
#[test]
fn follows_the_contract_with_the_server_of_openssh() {
    let Some(program) = std::env::var_os("MYTOPUS_TEST_SFTP_SERVER") else {
        println!("skipped, because MYTOPUS_TEST_SFTP_SERVER is not set");
        return;
    };
    // The server starts in the same folder as the client.
    let dir = tempfile::tempdir().unwrap();
    let path = "served/Anna's brain é #1/- ~ $HOME & 100% (c); d!";
    let open = || -> Box<dyn Remote> {
        let connection = Box::new(RealServer {
            program: program.clone(),
            folder: dir.path().into(),
        });
        let state = dir.path().into();
        Box::new(Sftp::with(connection, "here".into(), "anna".into(), path, state).unwrap())
    };
    contract::run(&open, Race::TwoComputers);
    assert_eq!(files_below(dir.path()), [""; 0]);
    assert!(dir.path().join(path).is_dir(), "the name was garbled");
}

#[test]
fn a_broken_upload_is_repeated() {
    let data = noise(10_000, 3);
    for kind in [Kind::OpenSsh, Kind::Rclone] {
        let server = Server::start(kind);
        let remote = server.open("brain");
        for (command, fault) in [
            ("cd", Fault::Before),
            ("mkdir", Fault::Before),
            ("put", Fault::Before),
            ("put", Fault::Half),
            ("put", Fault::After),
            ("ls", Fault::Before),
            ("rename", Fault::Before),
            ("rename", Fault::After),
        ] {
            server.plan(command, fault);
            remote.put_new("packs/1.age", &data).unwrap();
            assert!(remote.get("packs/1.age", 10_000).unwrap() == data);
            remote.delete("packs/1.age").unwrap();
            assert!(server.files().is_empty(), "{command}");
        }
        server.assert_nothing_planned();
    }
}

/// The program has waited long enough. More tries would only let the person wait for longer.
#[test]
fn if_nobody_answers_there_is_only_one_try() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    type Action = fn(&Sftp) -> Result<(), RemoteError>;
    let actions: [Action; 4] = [
        |remote| remote.list("").map(|_| ()),
        |remote| remote.get("1.age", 5).map(|_| ()),
        |remote| remote.put_new("1.age", b"x"),
        |remote| remote.delete("1.age"),
    ];
    for action in actions {
        // Only the first try fails, so a second one would work.
        server.plan("cd", Fault::Nobody);
        let error = action(&remote).unwrap_err();
        assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
        assert!(error.to_string().contains("nothing answers"), "{error}");
        server.assert_nothing_planned();
    }
}

#[test]
fn an_upload_that_never_works_is_an_error_and_leaves_no_trace_later() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    for _ in 0..4 {
        server.plan("put", Fault::Half);
    }
    let error = remote
        .put_new("packs/1.age", &noise(10_000, 1))
        .unwrap_err();
    assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
    server.assert_nothing_planned();
    assert_eq!(remote.list("").unwrap(), []);
    // Every try has removed what the one before had left behind.
    assert_eq!(server.files().len(), 1);
    // The last half goes as soon as there is a connection again.
    remote.put_new("packs/2.age", b"x").unwrap();
    assert_eq!(server.files(), ["/home/anna/packs/2.age"]);
}

#[test]
fn another_file_is_not_taken_for_ours_after_a_lost_answer() {
    for kind in [Kind::OpenSsh, Kind::Rclone] {
        let server = Server::start(kind);
        let remote = server.open("");
        let theirs = Fault::Meanwhile("/home/anna/packs/1.age", b"theirs");
        server.plan("rename", theirs);
        let answer = remote.put_new("packs/1.age", b"ours");
        assert!(matches!(answer, Err(RemoteError::AlreadyExists(_))));
        assert_eq!(remote.get("packs/1.age", 100).unwrap(), b"theirs");
        assert_eq!(server.files(), ["/home/anna/packs/1.age"]);
    }
}

#[test]
fn a_faster_computer_is_noticed_at_the_last_step() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    // The look before saw nothing, but then the server refuses the name.
    server.add("/home/anna/1.age", b"theirs");
    server.plan("ls", Fault::Prints(""));
    let answer = remote.put_new("1.age", b"ours");
    assert!(matches!(answer, Err(RemoteError::AlreadyExists(_))));
    assert_eq!(server.files(), ["/home/anna/1.age"]);
}

#[test]
fn broken_downloads_and_lists_are_repeated() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    let data = noise(10_000, 4);
    for name in ["packs/1.age", "keys/1.age", "mytopus.json"] {
        remote.put_new(name, &data).unwrap();
    }
    server.plan("get", Fault::Half);
    server.plan("get", Fault::Before);
    assert!(remote.get("packs/1.age", 10_000).unwrap() == data);
    // The second list of the second connection breaks.
    server.plan("ls -ln ./packs", Fault::Before);
    // A server that prints something that looks like a command.
    server.plan("ls -ln .", Fault::Prints("sftp> ls -ln .\nsftp> ls\n"));
    assert_eq!(remote.list("").unwrap().len(), 3);
    server.assert_nothing_planned();
}

#[test]
fn a_missing_folder_is_only_made_for_the_first_file() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("/srv/deep/brain");
    let before = server.folders();
    assert_eq!(remote.list("").unwrap(), []);
    assert_eq!(remote.list("packs/").unwrap(), []);
    let answer = remote.get("packs/1.age", 10);
    assert!(matches!(answer, Err(RemoteError::NotFound(_))));
    remote.delete("packs/1.age").unwrap();
    assert_eq!(server.folders(), before, "looking must not make folders");

    remote.put_new("packs/1.age", b"x").unwrap();
    assert_eq!(server.files(), ["/srv/deep/brain/packs/1.age"]);
    assert_eq!(server.folders(), before + 4);

    let remote = server.open("/root/brain");
    server.plan("mkdir", Fault::Refused("remote mkdir: Permission denied"));
    let error = remote.put_new("1.age", b"x").unwrap_err().to_string();
    assert!(error.contains("not able to make it"), "{error}");
}

/// "Missing" would be a dangerous answer for "you may not look".
#[test]
fn what_may_not_be_looked_at_is_not_missing() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    remote.put_new("packs/1.age", b"x").unwrap();
    let not_found = Fault::Refused("Can't ls: \"/home/anna/packs\" not found");
    server.plan("ls -ln ./packs", not_found);
    let error = remote.list("packs/").unwrap_err().to_string();
    assert!(error.contains("read the list of files"), "{error}");

    let denied = Fault::Refused("remote readdir(\"/home/anna/packs\"): Permission denied");
    server.plan("ls -ln ./packs", denied);
    let error = remote.list("").unwrap_err().to_string();
    assert!(error.contains("anna is not allowed to read"), "{error}");

    server.plan(
        "get",
        Fault::Refused("File \"/home/anna/packs/1.age\" not found."),
    );
    server.plan("ls -ln ./packs", not_found);
    let answer = remote.get("packs/1.age", 5);
    assert!(matches!(answer, Err(RemoteError::Other(_))), "{answer:?}");

    server.plan("rm", Fault::Refused("remote delete: Permission denied"));
    let error = remote.delete("packs/1.age").unwrap_err().to_string();
    assert!(error.contains("not allowed to delete files"), "{error}");

    server.plan("cd", Fault::Refused("stat remote: Permission denied"));
    let error = remote.list("").unwrap_err().to_string();
    assert!(error.contains("not allowed to open files"), "{error}");
    server.assert_nothing_planned();
}

#[test]
fn a_file_where_a_folder_should_be() {
    let server = Server::start(Kind::OpenSsh);
    server.add("/home/anna/brain", b"x");
    let error = server.open("brain").list("").unwrap_err().to_string();
    assert!(error.contains("really a folder"), "{error}");

    server.add("/home/anna/packs", b"x");
    let remote = server.open("");
    assert_eq!(remote.list("packs/").unwrap(), []);
    assert!(remote.put_new("packs/1.age", b"x").is_err());
    // A folder with the name of a file is never deleted.
    let folder = server.open("folder");
    folder.put_new("inside.age", b"x").unwrap();
    assert!(remote.delete("folder").is_err());
    assert_eq!(folder.list("").unwrap(), [file("inside.age", 1)]);
}

#[test]
fn a_full_server_is_explained_and_no_half_file_stays() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("Mytopus");
    remote.put_new("packs/1.age", b"x").unwrap();
    for (complaint, words) in [
        ("write remote \"/x\": Failure", "enough space left"),
        (
            "remote open \"/x\": Permission denied",
            "the user anna is not allowed to save files in the folder Mytopus on nas.example",
        ),
    ] {
        server.plan("put", Fault::Refused(complaint));
        let error = remote.put_new("packs/2.age", b"x").unwrap_err().to_string();
        assert!(error.contains(words), "{error}");
        assert!(!error.contains("/x"), "{error}");
        let asked = lock(&server.world).asked.join("\n");
        let (_, end) = asked.rsplit_once("\nput -f ").unwrap();
        assert!(end.contains("\n-rm ./packs/.mytopus-"), "{end}");
    }
    assert_eq!(remote.list("").unwrap(), [file("packs/1.age", 1)]);
}

#[test]
fn programs_that_have_to_be_stopped() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    server.plan("ls", Fault::Stopped(End::PrintedTooMuch));
    let error = remote.list("").unwrap_err().to_string();
    assert!(error.contains("far too many files"), "{error}");
    server.plan("ls", Fault::Stopped(End::TooSlow));
    assert_eq!(remote.list("").unwrap(), [], "the second try works");
    server.assert_nothing_planned();
}

#[test]
fn hostile_lists_do_no_harm() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("");
    server.plan(
        "ls",
        Fault::Prints(
            "-rw-r--r--    ? 0        0               5 Dec 26 05:22 ./good.age\n\
             -rw-r--r--    ? 0        0               6 Dec 26  2019 ./old.age\n\
             -rw-r--r--    ? 0        0               7 Dec 26 05:22 ./good.age\n\
             -rw-r--r--    ? 0        0        99999999999999999999999 Dec 26 05:22 ./huge.age\n\
             -rw-r--r--    ? 0        0               x Dec 26 05:22 ./odd.age\n\
             lrwxrwxrwx    ? 0        0               5 Dec 26 05:22 ./link.age\n\
             drwxr-xr-x    ? 0        0               5 Dec 26 05:22 ./..\n\
             -rw-r--r--    ? 0        0               5 Dec 26 05:22 ./../../escape.age\n\
             -rw-r--r--    ? 0        0               5 Dec 26 05:22 ./Photo of ./cat.age\n\
             -rw-r--r--    ? 0        0               5 Dec 26 05:22 ./a photo.age\n\
             -rw-r--r--    ? 0        0               5 Dec 26 05:22 /etc/passwd\n\
             -rw-r--r--    ? 0        0               5 Dec 26 05:22 passwd\n\
             -rw-r--r--\n\n   \nrubbish\n-\n\u{e9}\u{e9}\u{e9} \u{e9} \u{e9} \u{e9} \u{e9} ./x\n",
        ),
    );
    let files = remote.list("").unwrap();
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["good.age", "huge.age", "odd.age", "old.age"]);
    assert_eq!(files[0].size, 5);
    assert_eq!(files[1].size, files[2].size, "both are far too large");
}

#[test]
fn old_left_over_files_are_removed() {
    let server = Server::start(Kind::OpenSsh);
    let today = OffsetDateTime::now_utc().date();
    let days_ago = |days: i64| today - time::Duration::days(days);
    let ours = |n: u32| format!("/home/anna/packs/.mytopus-{n:032x}.tmp");
    lock(&server.world)
        .things
        .insert("/home/anna/packs".into(), None);
    for (path, date) in [
        (ours(1), text(days_ago(6))),
        (ours(2), "Feb 29  2020".into()),
        (ours(3), text(days_ago(1))),
        (ours(4), text(today)),
        ("/home/anna/packs/.other.tmp".into(), text(days_ago(100))),
        ("/home/anna/packs/old.age".into(), text(days_ago(100))),
    ] {
        server.add(&path, b"x");
        lock(&server.world).dates.insert(path, date);
    }
    let remote = server.open("");
    remote.put_new("packs/new.age", b"x").unwrap();
    let files = server.files();
    for (path, stays) in [
        (ours(1), false),
        (ours(2), false),
        (ours(3), true),
        (ours(4), true),
        ("/home/anna/packs/.other.tmp".into(), true),
        ("/home/anna/packs/old.age".into(), true),
        ("/home/anna/packs/new.age".into(), true),
    ] {
        assert_eq!(files.contains(&path), stays, "{path}");
    }
    assert_eq!(files.len(), 5);
}

#[test]
fn names_are_never_options() {
    let server = Server::start(Kind::OpenSsh);
    let remote = server.open("-rf");
    for name in ["-rf", "-r/-p.age"] {
        remote.put_new(name, b"x").unwrap();
        assert_eq!(remote.get(name, 5).unwrap(), b"x");
        assert_eq!(remote.list(name).unwrap(), [file(name, 1)]);
        remote.delete(name).unwrap();
    }
    let known = ["-ln", "-lan", "-l", "-f"];
    for line in &lock(&server.world).asked {
        let mut rest = line.split(' ').skip(1);
        assert!(
            rest.all(|word| !word.starts_with('-') || known.contains(&word)),
            "{line}"
        );
    }
}

#[test]
fn folders_as_people_type_them() {
    for (path, base) in [
        ("", "."),
        ("~", "."),
        ("~/", "."),
        ("./", "."),
        (" Mytopus ", "./Mytopus"),
        ("~/a//b/", "./a/b"),
        ("-rf", "./-rf"),
        ("~anna", "./~anna"),
        ("Anna's Gehirn \u{1f419}", "./Anna's Gehirn \u{1f419}"),
        ("/", "/"),
        ("/srv/./brain/", "/srv/brain"),
    ] {
        assert_eq!(checked_base(path).unwrap(), base, "{path:?}");
    }
    let too_long = "x/".repeat(400);
    for path in [
        "a\"b", "a\\b", "a\nput x", "a\rb", "a\0b", "a*", "a?", "[a]", "{a}", "../a", "a/..",
        "/..", &too_long,
    ] {
        assert!(checked_base(path).is_err(), "{path:?}");
    }
    let server = Server::start(Kind::OpenSsh);
    for (path, shown) in [
        ("", "home folder of anna on nas.example (SFTP)"),
        ("a/b", "folder a/b on nas.example (SFTP)"),
        ("/a", "folder /a on nas.example (SFTP)"),
    ] {
        assert_eq!(server.open(path).describe(), shown);
    }
}

#[test]
fn dates_in_lists() {
    let date = |year, month: u8, day| {
        Date::from_calendar_date(year, Month::try_from(month).unwrap(), day).unwrap()
    };
    let today = date(2027, 1, 2);
    for (text, expected) in [
        (" Jan  2 04:30", Some(date(2027, 1, 2))),
        // Somewhere it is already tomorrow.
        ("Jan  3 00:10", Some(date(2027, 1, 3))),
        ("Jan  4 00:10", Some(date(2026, 1, 4))),
        ("Dec 31 23:59", Some(date(2026, 12, 31))),
        ("Feb 29  2024", Some(date(2024, 2, 29))),
        ("Feb 29  2023", None),
        ("Feb 29 12:00", None),
        ("Mai  1 12:00", None),
        ("Dec 32 12:00", None),
        ("Dec 26", None),
        ("Dec 26 99999999999", None),
        ("", None),
    ] {
        assert_eq!(read_date(text, today), expected, "{text}");
    }
}
