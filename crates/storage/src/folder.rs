//! The copy in a folder: on this computer, on a USB drive, on a network drive, or in the folder
//! that the program of a cloud drive keeps up to date.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use mytopus_core::remote::{Remote, RemoteError, RemoteFile, check_name};
use sha2::{Digest, Sha256};

use crate::names::{self, Entry};

/// An unfinished file this old was left behind by a program or computer that stopped.
const LEFT_OVER: Duration = Duration::from_secs(24 * 60 * 60);
/// Publishing a file takes a moment. A lock this old has no owner any more.
const LOCK_LEFT_OVER: Duration = Duration::from_secs(10 * 60);
/// How long to wait for another program that publishes a file with the same name.
const LOCK_PATIENCE: Duration = Duration::from_secs(5);

pub(crate) struct Folder {
    base: PathBuf,
    /// Subfolders that were already searched for left-over files.
    cleaned: Mutex<HashSet<String>>,
}

impl Folder {
    /// Only looks at the settings. Whether the folder is there is checked at every use, because
    /// a drive can come and go.
    pub(crate) fn open(path: &Path) -> Result<Folder, RemoteError> {
        if !path.is_absolute() {
            let example = if cfg!(windows) {
                r"D:\Backup"
            } else {
                "/media/backup"
            };
            return Err(RemoteError::Other(format!(
                "please give the whole path of the folder, for example {example}"
            )));
        }
        Ok(Folder {
            base: path.to_path_buf(),
            cleaned: Mutex::default(),
        })
    }

    /// The chosen folder itself must be there. If its drive is not connected, "the folder is
    /// empty" would be a dangerous answer, and nothing may be created in its place.
    ///
    /// Returns the real path, because the chosen folder may be a link (on a Mac, `~/OneDrive`
    /// is one). Below it, no links are followed. Some virtual drives can't tell a real path.
    fn real_base(&self) -> Result<PathBuf, RemoteError> {
        match fs::metadata(&self.base) {
            Ok(found) if found.is_dir() => {
                Ok(fs::canonicalize(&self.base).unwrap_or_else(|_| self.base.clone()))
            }
            Ok(_) => Err(RemoteError::Other(format!(
                "{} is a file, not a folder",
                self.base.display()
            ))),
            Err(error) if error.kind() == ErrorKind::PermissionDenied => Err(self.problem(&error)),
            Err(_) => Err(RemoteError::Unreachable(format!(
                "the folder {} is not there. If it is on another drive or computer, check that \
                 it is connected and switched on",
                self.base.display()
            ))),
        }
    }

    /// Path of a subfolder, or nothing if it does not exist. With `create`, missing subfolders
    /// are made, but never the chosen folder itself. Links are refused, because they could lead
    /// out of the chosen folder.
    fn subfolder(&self, folder: &str, create: bool) -> Result<Option<PathBuf>, RemoteError> {
        let mut path = self.real_base()?;
        for part in folder.split('/').filter(|part| !part.is_empty()) {
            path.push(part);
            let mut found = fs::symlink_metadata(&path);
            if create && is_missing(&found) {
                match fs::create_dir(&path) {
                    // Another program may have been faster.
                    Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                        return Err(self.problem(&error));
                    }
                    _ => found = fs::symlink_metadata(&path),
                }
            }
            match found {
                Ok(found) if found.is_dir() => {}
                Ok(_) => {
                    return Err(RemoteError::Other(format!(
                        "{part} in the folder {} should be a normal folder, but it is a file or \
                         a link",
                        self.base.display()
                    )));
                }
                Err(error) if error.kind() == ErrorKind::NotFound && !create => return Ok(None),
                Err(error) => return Err(self.problem(&error)),
            }
        }
        Ok(Some(path))
    }

    fn entries(&self, folder: &str) -> Result<Vec<Entry>, RemoteError> {
        let Some(path) = self.subfolder(folder, false)? else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        for entry in fs::read_dir(&path).map_err(|error| self.problem(&error))? {
            let entry = entry.map_err(|error| self.problem(&error))?;
            // Neither call follows links, so a link is neither a file nor a folder here.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if kind.is_dir() {
                entries.push(Entry::Folder { name });
            } else if kind.is_file() {
                match entry.metadata() {
                    Ok(found) => entries.push(Entry::File {
                        name,
                        size: found.len(),
                    }),
                    // Deleted a moment ago.
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(self.problem(&error)),
                }
            }
        }
        Ok(entries)
    }

    /// Search every subfolder once for left-over files. `now` is the time on the drive itself,
    /// because the clock of a network drive may differ from ours.
    fn clean_up_once(&self, folder: &str, path: &Path, now: SystemTime) {
        let mut cleaned = self.cleaned.lock().unwrap_or_else(PoisonError::into_inner);
        if cleaned.insert(folder.to_string()) {
            clean_up(path, now);
        }
    }

    /// Say in plain words what went wrong.
    fn problem(&self, error: &io::Error) -> RemoteError {
        let folder = self.base.display();
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
                RemoteError::Other(format!("there is no space left in the folder {folder}"))
            }
            ErrorKind::PermissionDenied => RemoteError::Other(format!(
                "this computer does not allow Mytopus to use the folder {folder}"
            )),
            ErrorKind::ReadOnlyFilesystem => {
                RemoteError::Other(format!("the folder {folder} is write-protected"))
            }
            ErrorKind::ResourceBusy => RemoteError::Other(format!(
                "another program is using a file in the folder {folder}. Please try again"
            )),
            ErrorKind::NotFound
            | ErrorKind::NotConnected
            | ErrorKind::TimedOut
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable
            | ErrorKind::NetworkDown
            | ErrorKind::StaleNetworkFileHandle => {
                RemoteError::Unreachable(format!("the connection to the folder {folder} was lost"))
            }
            _ => RemoteError::Other(format!("the folder {folder} has a problem: {error}")),
        }
    }
}

impl Remote for Folder {
    fn describe(&self) -> String {
        format!("folder {}", self.base.display())
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        names::collect(prefix, |folder| self.entries(folder))
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        let missing = || RemoteError::NotFound(name.into());
        let (folder, file) = checked(name)?;
        let path = self
            .subfolder(folder, false)?
            .ok_or_else(missing)?
            .join(file);
        let found = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(missing()),
            other => other.map_err(|error| self.problem(&error))?,
        };
        if !found.is_file() {
            return Err(RemoteError::Other(format!("{name} is not a normal file")));
        }
        if found.len() > max {
            return Err(RemoteError::TooLarge(name.into()));
        }
        let mut data = Vec::new();
        // The file could have grown since, so the limit counts while reading too.
        File::open(&path)
            .and_then(|file| file.take(max.saturating_add(1)).read_to_end(&mut data))
            .map_err(|error| self.problem(&error))?;
        if data.len() as u64 > max {
            return Err(RemoteError::TooLarge(name.into()));
        }
        Ok(data)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        let explain = |error: io::Error| match error.kind() {
            ErrorKind::AlreadyExists => RemoteError::AlreadyExists(name.into()),
            _ => self.problem(&error),
        };
        let (folder, file) = checked(name)?;
        let path = self
            .subfolder(folder, true)?
            .ok_or_else(|| self.problem(&ErrorKind::NotFound.into()))?;
        let target = path.join(file);
        // Only saves time. The final step makes sure of it.
        if fs::symlink_metadata(&target).is_ok() {
            return Err(RemoteError::AlreadyExists(name.into()));
        }
        let unfinished = Unfinished(path.join(names::unfinished_name()?));
        let now = write_new(&unfinished.0, data).map_err(explain)?;
        publish(&unfinished.0, &target).map_err(explain)?;
        drop(unfinished);
        flush_folder(&path);
        self.clean_up_once(folder, &path, now);
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        let (folder, file) = checked(name)?;
        let Some(path) = self.subfolder(folder, false)? else {
            return Ok(());
        };
        match remove(&path.join(file)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(self.problem(&error)),
            _ => Ok(()),
        }
    }
}

/// Check a name and split it into subfolder and file.
fn checked(name: &str) -> Result<(&str, &str), RemoteError> {
    check_name(name)?;
    if name.split('/').any(is_device_name) {
        return Err(RemoteError::BadName(name.into()));
    }
    Ok(names::split(name))
}

/// Remove files that an interrupted Mytopus left behind in this folder long ago. A failure here
/// does no harm.
pub(crate) fn clean_up(path: &Path, now: SystemTime) {
    for entry in fs::read_dir(path).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_str().is_some_and(names::is_unfinished);
        if ours
            && let Ok(found) = entry.metadata()
            && found.is_file()
            && is_older(&found, now, LEFT_OVER)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// A file that is still being written. It disappears whatever goes wrong.
pub(crate) struct Unfinished(pub(crate) PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        // After the final step it may already be gone.
        let _ = remove(&self.0);
    }
}

/// Write a new file down to the disk. Returns the time on that disk.
fn write_new(path: &Path, data: &[u8]) -> io::Result<SystemTime> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(data)?;
    match file.sync_all() {
        // Some network and cloud drives have no such command. They look after it themselves.
        Err(error)
            if !matches!(
                error.kind(),
                ErrorKind::Unsupported | ErrorKind::InvalidInput
            ) =>
        {
            return Err(error);
        }
        _ => {}
    }
    file.metadata()?.modified()
}

/// Give a finished file its real name, in one step and only if the name is still free.
fn publish(unfinished: &Path, target: &Path) -> io::Result<()> {
    match fs::hard_link(unfinished, target) {
        // The file has two names now. The caller removes the first one.
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(error),
        // Most USB drives and some network and cloud drives allow only one name per file.
        Err(_) => move_with_lock(unfinished, target),
    }
}

/// Without hard links there is no way that works everywhere to say "rename, but never replace".
/// So every Mytopus first makes a small lock file, which only one of them can make, and only
/// then looks whether the name is free and moves the file there.
fn move_with_lock(unfinished: &Path, target: &Path) -> io::Result<()> {
    let _lock = Lock::take(unfinished, target)?;
    match fs::symlink_metadata(target) {
        Ok(_) => Err(ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => fs::rename(unfinished, target),
        Err(error) => Err(error),
    }
}

/// The lock for one file name. Its own name looks like that of an unfinished file, so it is never
/// listed and is cleaned up in the same way if a computer stops in the middle.
struct Lock(PathBuf);

impl Lock {
    fn take(unfinished: &Path, target: &Path) -> io::Result<Lock> {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let id = names::hex(&Sha256::digest(name.as_bytes())[..16]);
        let path = target.with_file_name(names::unfinished_name_for(&id));
        let end = Instant::now() + LOCK_PATIENCE;
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Lock(path)),
                // Windows says "denied" for a file that is just being deleted.
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::AlreadyExists | ErrorKind::PermissionDenied
                    ) => {}
                Err(error) => return Err(error),
            }
            if Instant::now() > end {
                return Err(ErrorKind::ResourceBusy.into());
            }
            // The file we just wrote tells the time on this drive.
            if let (Ok(lock), Ok(now)) = (fs::metadata(&path), fs::metadata(unfinished))
                && let Ok(now) = now.modified()
                && is_older(&lock, now, LOCK_LEFT_OVER)
            {
                let _ = fs::remove_file(&path);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = remove(&self.0);
    }
}

/// Virus scanners and cloud drive programs like to hold new files for a moment on Windows, so
/// deleting gets a few tries.
fn remove(path: &Path) -> io::Result<()> {
    for pause in [20, 40, 80, 160] {
        match fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                thread::sleep(Duration::from_millis(pause));
            }
            done => return done,
        }
    }
    fs::remove_file(path)
}

/// Make sure that the new name survives a power cut. Only Unix systems offer this for folders,
/// and the file itself is already safe, so a failure is not an error.
fn flush_folder(path: &Path) {
    if cfg!(unix)
        && let Ok(folder) = File::open(path)
    {
        let _ = folder.sync_all();
    }
}

fn is_missing<T>(found: &io::Result<T>) -> bool {
    matches!(found, Err(error) if error.kind() == ErrorKind::NotFound)
}

fn is_older(file: &fs::Metadata, now: SystemTime, age: Duration) -> bool {
    file.modified()
        .is_ok_and(|then| now.duration_since(then).is_ok_and(|passed| passed > age))
}

/// `nul.age` and the like are devices on Windows: writing there succeeds, and the data is gone.
/// Refused everywhere, because a folder may be used by different computers.
fn is_device_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default();
    matches!(stem, "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|device| {
            stem.strip_prefix(device)
                .is_some_and(|number| number.len() == 1 && number.as_bytes()[0].is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use tempfile::TempDir;

    use super::*;

    fn temporary() -> (TempDir, Folder) {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::open(dir.path()).unwrap();
        (dir, folder)
    }

    /// All file names below a folder, hidden ones too.
    fn everything(path: &Path) -> Vec<String> {
        let mut names = Vec::new();
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            names.push(entry.file_name().to_string_lossy().into_owned());
            if entry.file_type().unwrap().is_dir() {
                names.extend(everything(&entry.path()));
            }
        }
        names.sort();
        names
    }

    fn make_old(path: &Path, days: u64) {
        let then = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(then).unwrap();
    }

    /// A link from `link` to the folder `target`. On Windows a junction, which needs no rights.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let done = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([link, target])
                .output()
                .unwrap();
            assert!(done.status.success());
        }
    }

    #[test]
    fn a_missing_drive_is_an_error_and_stays_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not plugged in").join("Backup");
        let folder = Folder::open(&path).unwrap();
        let answers = [
            folder.list("").map(|_| ()),
            folder.list("packs/").map(|_| ()),
            folder.get("packs/1.age", 10).map(|_| ()),
            folder.put_new("packs/1.age", b"x"),
            folder.delete("packs/1.age"),
        ];
        for answer in answers {
            let error = answer.unwrap_err();
            assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
            assert!(error.to_string().contains("is not there"), "{error}");
        }
        assert!(everything(dir.path()).is_empty());
    }

    #[test]
    fn only_whole_paths_are_accepted() {
        for path in ["", "Backup", "./Backup", "../Backup"] {
            assert!(Folder::open(Path::new(path)).is_err(), "{path}");
        }
        #[cfg(windows)]
        for path in [r"D:", r"D:Backup", r"\Backup"] {
            assert!(Folder::open(Path::new(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn a_file_is_not_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, b"x").unwrap();
        let folder = Folder::open(&path).unwrap();
        assert!(matches!(folder.list(""), Err(RemoteError::Other(_))));
        assert!(folder.put_new("a.age", b"x").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"x");
    }

    #[test]
    fn works_with_names_of_any_language_and_long_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut path = dir.path().join("Sicherung für Zoë ملفاتي 備份 🐙");
        for _ in 0..3 {
            path.push("a rather long folder name ".repeat(4).trim_end());
        }
        fs::create_dir_all(&path).unwrap();
        let folder = Folder::open(&path).unwrap();
        let name = format!("packs/{}.age", "7".repeat(100));
        folder.put_new(&name, b"hello").unwrap();
        assert_eq!(folder.get(&name, 5).unwrap(), b"hello");
        let listed = folder.list("packs/").unwrap();
        assert_eq!(listed, [RemoteFile { name, size: 5 }]);
        assert!(folder.describe().contains("ملفاتي"));
    }

    #[test]
    fn nothing_unfinished_stays_behind() {
        let (dir, folder) = temporary();
        folder.put_new("packs/1.age", b"first").unwrap();
        assert!(matches!(
            folder.put_new("packs/1.age", b"second"),
            Err(RemoteError::AlreadyExists(_))
        ));
        assert_eq!(everything(dir.path()), ["1.age", "packs"]);
    }

    #[test]
    fn links_are_not_followed() {
        let (dir, folder) = temporary();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("private.txt"), b"private").unwrap();
        link_folder(outside.path(), &dir.path().join("packs"));

        assert!(folder.get("packs/private.txt", 100).is_err());
        assert!(folder.put_new("packs/new.age", b"x").is_err());
        assert!(folder.delete("packs/private.txt").is_err());
        assert!(folder.list("packs/").is_err());
        assert_eq!(folder.list("").unwrap(), []);
        assert_eq!(everything(outside.path()), ["private.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn links_to_files_are_not_followed() {
        let (dir, folder) = temporary();
        let outside = tempfile::tempdir().unwrap();
        let private = outside.path().join("private.txt");
        fs::write(&private, b"private").unwrap();
        std::os::unix::fs::symlink(&private, dir.path().join("1.age")).unwrap();
        assert_eq!(folder.list("").unwrap(), []);
        assert!(folder.get("1.age", 100).is_err());
        assert!(matches!(
            folder.put_new("1.age", b"x"),
            Err(RemoteError::AlreadyExists(_))
        ));
        folder.delete("1.age").unwrap();
        assert_eq!(fs::read(&private).unwrap(), b"private");
    }

    #[test]
    fn the_chosen_folder_may_itself_be_a_link() {
        // For example ~/OneDrive on a Mac.
        let real = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("Cloud");
        link_folder(real.path(), &link);
        let folder = Folder::open(&link).unwrap();
        folder.put_new("packs/1.age", b"x").unwrap();
        assert_eq!(folder.list("").unwrap().len(), 1);
        assert_eq!(everything(real.path()), ["1.age", "packs"]);
    }

    #[test]
    fn cleans_up_only_our_own_old_files() {
        let (dir, folder) = temporary();
        let packs = dir.path().join("packs");
        fs::create_dir(&packs).unwrap();
        let ours_old = names::unfinished_name().unwrap();
        let ours_new = names::unfinished_name().unwrap();
        let old = [ours_old.as_str(), "letter.tmp", ".mytopus-letter.tmp"];
        for name in old {
            fs::write(packs.join(name), b"x").unwrap();
            make_old(&packs.join(name), 2);
        }
        fs::write(packs.join(&ours_new), b"x").unwrap();
        make_old(&packs.join(&ours_new), 0);

        folder.put_new("packs/1.age", b"x").unwrap();
        let mut expected = vec![
            ours_new.as_str(),
            ".mytopus-letter.tmp",
            "1.age",
            "letter.tmp",
        ];
        expected.sort_unstable();
        assert_eq!(everything(&packs), expected);
    }

    #[test]
    fn drives_without_hard_links_are_safe_too() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("1.age");
        let start = Barrier::new(8);
        let results: Vec<_> = thread::scope(|scope| {
            let threads: Vec<_> = (0..8u8)
                .map(|n| {
                    let (dir, target, start) = (dir.path(), &target, &start);
                    scope.spawn(move || {
                        let unfinished = dir.join(names::unfinished_name().unwrap());
                        write_new(&unfinished, &[n; 1000]).unwrap();
                        start.wait();
                        let moved = move_with_lock(&unfinished, target);
                        drop(Unfinished(unfinished));
                        moved
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let mut winner = None;
        for (n, result) in results.into_iter().enumerate() {
            match result {
                Ok(()) => assert!(winner.replace(n as u8).is_none(), "two winners"),
                Err(error) => assert_eq!(error.kind(), ErrorKind::AlreadyExists),
            }
        }
        assert_eq!(fs::read(&target).unwrap(), [winner.unwrap(); 1000]);
        assert_eq!(everything(dir.path()), ["1.age"]);
    }

    #[test]
    fn an_old_lock_does_not_block_for_ever() {
        let dir = tempfile::tempdir().unwrap();
        let unfinished = dir.path().join(names::unfinished_name().unwrap());
        write_new(&unfinished, b"x").unwrap();
        let target = dir.path().join("1.age");

        let lock = Lock::take(&unfinished, &target).unwrap();
        let path = lock.0.clone();
        std::mem::forget(lock);
        assert!(names::is_unfinished(
            path.file_name().unwrap().to_str().unwrap()
        ));
        // Somebody else holds it.
        let busy = move_with_lock(&unfinished, &target).unwrap_err();
        assert_eq!(busy.kind(), ErrorKind::ResourceBusy);
        assert!(!target.exists());
        // That somebody has stopped long ago.
        make_old(&path, 1);
        move_with_lock(&unfinished, &target).unwrap();
        assert_eq!(everything(dir.path()), ["1.age"]);
    }

    #[test]
    fn device_names_are_refused() {
        let (dir, folder) = temporary();
        for name in ["nul", "nul.age", "packs/com1.age", "aux/1.age", "lpt0"] {
            assert!(
                matches!(folder.put_new(name, b"x"), Err(RemoteError::BadName(_))),
                "{name}"
            );
            assert!(folder.get(name, 1).is_err(), "{name}");
        }
        for name in ["null.age", "com.age", "com10.age", "console"] {
            folder.put_new(name, b"x").unwrap();
        }
        assert_eq!(everything(dir.path()).len(), 4);
    }
}
