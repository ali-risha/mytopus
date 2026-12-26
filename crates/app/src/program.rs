//! The program that agents start. It gets a place of its own, `bin` in the data folder, because
//! the app itself can be moved, updated, or run from a disk image, and because an update must work
//! while agents have the program running.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use mytopus_core::files;
use mytopus_core::ids::{hex, random_bytes};
use mytopus_core::store::lock;
use serde::{Deserialize, Serialize};

use crate::error::{Answer, ApiError, Code};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Programs that were replaced while they were running.
const OLD: &str = "old-";

/// Where the program was copied from: `bin/origin.json`.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Origin {
    version: String,
    path: PathBuf,
    /// Size and time of the file.
    stamp: String,
    /// Size and time of our copy, to notice if somebody or something changed it.
    #[serde(default)]
    copy: String,
}

fn stamp(file: &Path) -> io::Result<String> {
    let found = fs::metadata(file)?;
    Ok(format!("{} {:?}", found.len(), found.modified().ok()))
}

/// Where agents find the program, whether it is there yet or not.
pub(crate) fn target(home: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        "mytopus.exe"
    } else {
        "mytopus"
    };
    home.join("bin").join(name)
}

fn numbers(version: &str) -> Vec<u64> {
    let main = version.split(['-', '+']).next().unwrap_or(version);
    main.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// Put this program there, unless the one there is just as good. A newer one is never replaced
/// by an older one.
pub(crate) fn settle(home: &Path, program: &Path) -> Answer<PathBuf> {
    let target = target(home);
    if program == target {
        return Ok(target);
    }
    let folder = home.join("bin");
    let note = folder.join("origin.json");
    // Two programs that start at the same time must not get in each other's way. If the other one
    // takes very long, a second copy does no harm.
    let _turn = files::private_dir(&folder)
        .ok()
        .and_then(|()| lock(&home.join("bin.lock"), Duration::from_secs(20)).ok());
    let Ok(stamp_now) = stamp(program) else {
        if target.is_file() {
            return Ok(target);
        }
        return Err(ApiError::new(
            Code::Internal,
            format!(
                "The Mytopus program was not found at {}.",
                program.display()
            ),
        )
        .hint("Install Mytopus again."));
    };
    let origin = Origin {
        version: VERSION.into(),
        path: program.to_owned(),
        stamp: stamp_now,
        copy: String::new(),
    };
    if target.is_file() {
        let data = files::read(&note, 10_000).ok().flatten();
        let old = data.and_then(|d| serde_json::from_slice::<Origin>(&d).ok());
        if let Some(old) = old {
            let is_newer = numbers(VERSION) > numbers(&old.version);
            let is_older = numbers(VERSION) < numbers(&old.version);
            let is_rebuilt = old.path == origin.path && old.stamp != origin.stamp;
            let is_whole = stamp(&target).is_ok_and(|now| now == old.copy);
            if is_whole && (is_older || (!is_newer && !is_rebuilt)) {
                return Ok(target);
            }
        }
    }

    let failed = |e| ApiError::file(&target, &e);
    files::private_dir(&folder).map_err(failed)?;
    let number = hex(&random_bytes::<6>());
    let new = folder.join(format!("new-{number}"));
    let put = copy(program, &new).and_then(|()| {
        // A program that runs can't be replaced on Windows, but it can be renamed.
        if target.exists() {
            fs::rename(&target, folder.join(format!("{OLD}{number}")))?;
        }
        fs::rename(&new, &target)
    });
    if let Err(e) = put {
        let _ = fs::remove_file(&new);
        if !target.is_file() {
            // Better the old program than none.
            let _ = fs::rename(folder.join(format!("{OLD}{number}")), &target);
        }
        return Err(failed(e));
    }
    let origin = Origin {
        copy: stamp(&target).map_err(failed)?,
        ..origin
    };
    let note_text = serde_json::to_vec_pretty(&origin).expect("this is valid JSON");
    files::replace(&note, &note_text).map_err(failed)?;
    // The ones that still run are removed the next time.
    for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(OLD) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(target)
}

/// Copy what is in the program, and nothing else. On a Mac, `fs::copy` also copies the note that the
/// app came from the internet. The system asks the person about the app, but it would simply refuse
/// to start this program for an agent.
fn copy(program: &Path, new: &Path) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o700);
    let mut file = options.open(new)?;
    io::copy(&mut fs::File::open(program)?, &mut file)?;
    // Without this, a power cut could leave an empty file under the right name.
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_copy_does_not_count_as_downloaded() {
        const MARK: &str = "com.apple.quarantine";
        let xattr = |args: &[&str], file: &Path| {
            let mut command = std::process::Command::new("/usr/bin/xattr");
            let output = command.args(args).arg(file).output().unwrap();
            output.status.success()
        };
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("mytopus");
        fs::write(&program, "one").unwrap();
        assert!(xattr(&["-w", MARK, "0081;65000000;Safari;"], &program));
        let target = settle(&dir.path().join("home"), &program).unwrap();
        assert!(xattr(&["-p", MARK], &program));
        assert!(!xattr(&["-p", MARK], &target));
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_can_be_started() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("mytopus");
        fs::write(&program, "#!/bin/sh\nexit 7\n").unwrap();
        // Whoever unpacked it forgot that it is a program.
        fs::set_permissions(&program, fs::Permissions::from_mode(0o600)).unwrap();
        let target = settle(&dir.path().join("home"), &program).unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let ended = std::process::Command::new(&target).status().unwrap();
        assert_eq!(ended.code(), Some(7));
    }

    #[test]
    fn the_program_gets_a_place_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let program = dir.path().join("app/mytopus.exe");
        assert!(settle(&home, &program).is_err());
        fs::create_dir(dir.path().join("app")).unwrap();
        fs::write(&program, "one").unwrap();
        let target = settle(&home, &program).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "one");

        // Another copy of the same version does not take its place.
        let other = dir.path().join("other");
        fs::write(&other, "other").unwrap();
        assert_eq!(settle(&home, &other).unwrap(), target);
        assert_eq!(fs::read_to_string(&target).unwrap(), "one");

        // The app was updated.
        fs::write(&program, "one and a half").unwrap();
        settle(&home, &program).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "one and a half");
        let names = fs::read_dir(home.join("bin")).unwrap();
        assert_eq!(names.count(), 2);

        // The program that agents started has nothing to do.
        assert_eq!(settle(&home, &target).unwrap(), target);
        fs::remove_file(&program).unwrap();
        assert_eq!(settle(&home, &program).unwrap(), target);
    }

    #[test]
    fn an_older_program_never_replaces_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("program");
        fs::write(&program, "old").unwrap();
        let target = target(dir.path());
        fs::create_dir(target.parent().unwrap()).unwrap();
        let write = |version: &str, text: &str| {
            fs::write(&target, text).unwrap();
            let origin = Origin {
                version: version.into(),
                path: "/somewhere".into(),
                stamp: String::new(),
                copy: stamp(&target).unwrap(),
            };
            let note = target.with_file_name("origin.json");
            fs::write(note, serde_json::to_vec(&origin).unwrap()).unwrap();
        };
        write("99.0.0", "new");
        settle(dir.path(), &program).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        write("0.0.9", "new");
        settle(dir.path(), &program).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        assert!(numbers("0.10.0") > numbers("0.9.9-beta"));
    }
}
