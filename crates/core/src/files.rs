//! Safe reading and writing of local files: private permissions, no half-written files.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use crate::ids::{hex, random_bytes};

/// Create a folder, and its parents, that only this user can open. On Windows the user's own
/// profile folder already has such permissions.
pub fn private_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn private_options() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Put a complete new version of a file in place in one step. After a crash the file has either
/// the old or the new content, never a mix.
pub fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    private_dir(dir)?;
    let temp = dir.join(format!(".mytopus-{}.tmp", hex(&random_bytes::<8>())));
    let written = (|| {
        let mut file = private_options().write(true).create_new(true).open(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        rename(&temp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written?;
    sync_dir(dir);
    Ok(())
}

/// Virus scanners and search indexers on Windows open new files for a moment. Then a rename
/// fails although nothing is wrong, so try a few times.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut wait = Duration::from_millis(5);
    loop {
        match fs::rename(from, to) {
            Err(e)
                if cfg!(windows)
                    && e.kind() == io::ErrorKind::PermissionDenied
                    && wait < Duration::from_secs(1) =>
            {
                std::thread::sleep(wait);
                wait *= 2;
            }
            other => return other,
        }
    }
}

/// Make sure a new file name survives a power cut. Windows has no such call for folders.
fn sync_dir(dir: &Path) {
    if cfg!(unix)
        && let Ok(dir) = File::open(dir)
    {
        let _ = dir.sync_all();
    }
}

/// Add complete lines to the end of a file and wait until they are on the disk.
///
/// If an earlier crash left half a line at the end, that half is removed first. The caller must
/// hold the brain's lock.
pub fn append_lines(path: &Path, lines: &str) -> io::Result<()> {
    debug_assert!(lines.ends_with('\n'));
    let existed = path.exists();
    let mut file = private_options()
        .read(true)
        .append(true)
        .create(true)
        .open(path)?;
    let complete = complete_len(&mut file)?;
    if file.metadata()?.len() != complete {
        // Appending files can't be shortened on Windows, so open it once more.
        OpenOptions::new()
            .write(true)
            .open(path)?
            .set_len(complete)?;
    }
    file.write_all(lines.as_bytes())?;
    file.sync_all()?;
    if !existed && let Some(dir) = path.parent() {
        sync_dir(dir);
    }
    Ok(())
}

/// Length up to and including the last line break.
fn complete_len(file: &mut File) -> io::Result<u64> {
    use std::io::{Seek, SeekFrom};
    let mut end = file.metadata()?.len();
    let mut buffer = [0; 4096];
    while end > 0 {
        let size = end.min(buffer.len() as u64) as usize;
        let start = end - size as u64;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buffer[..size])?;
        if let Some(at) = buffer[..size].iter().rposition(|b| *b == b'\n') {
            return Ok(start + at as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

/// Read a file that must not be larger than `max` bytes. `None` if it does not exist.
pub fn read(path: &Path, max: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut data = Vec::new();
    file.take(max.saturating_add(1)).read_to_end(&mut data)?;
    if data.len() as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "the file is too large",
        ));
    }
    Ok(Some(data))
}

/// Delete a file. Fine if it is already gone.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/file");
        assert_eq!(read(&path, 10).unwrap(), None);
        replace(&path, b"one").unwrap();
        replace(&path, b"second").unwrap();
        assert_eq!(read(&path, 6).unwrap().unwrap(), b"second");
        assert_eq!(
            read(&path, 5).unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
        }
        remove(&path).unwrap();
        remove(&path).unwrap();
    }

    #[test]
    fn half_a_line_from_a_crash_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        append_lines(&path, "one\ntwo\n").unwrap();
        let long = "x".repeat(10_000);
        fs::write(&path, format!("one\ntwo\n{long}")).unwrap();
        append_lines(&path, "three\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwo\nthree\n");
        fs::write(&path, "only half").unwrap();
        append_lines(&path, "whole\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "whole\n");
    }
}
