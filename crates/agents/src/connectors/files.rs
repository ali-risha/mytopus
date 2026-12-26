//! Reading and writing single files of an agent, without following links and without ever leaving
//! a half-written file behind.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use sha2::{Digest, Sha256};

use super::edit::LARGEST_FILE;
use crate::AgentError;

pub(crate) fn unknown(path: &Path, why: impl Into<String>) -> AgentError {
    AgentError::Unknown {
        path: path.to_owned(),
        why: why.into(),
    }
}

pub(crate) fn failed(path: &Path, source: io::Error) -> AgentError {
    AgentError::Io {
        path: path.to_owned(),
        source,
    }
}

/// SHA-256 as hexadecimal text.
pub(crate) fn hash(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The path of a file inside of a folder. `name` is a checked name with forward slashes.
pub(crate) fn below(folder: &Path, name: &str) -> PathBuf {
    let mut path = folder.to_owned();
    path.extend(name.split('/'));
    path
}

/// What is at `path`, without following a link. `None` if nothing is there.
pub(crate) fn look(path: &Path) -> Result<Option<Metadata>, AgentError> {
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(Some(found)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(failed(path, error)),
    }
}

/// Reads a file. `None` if it is not there. Links, folders and huge files are refused.
pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>, AgentError> {
    let Some(found) = look(path)? else {
        return Ok(None);
    };
    if found.is_symlink() {
        return Err(AgentError::Link(path.to_owned()));
    }
    if !found.is_file() {
        return Err(unknown(path, "it is not a file"));
    }
    let limit = LARGEST_FILE as u64 + 1;
    let mut data = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit).read_to_end(&mut data))
        .map_err(|error| failed(path, error))?;
    if data.len() > LARGEST_FILE {
        let limit = LARGEST_FILE / 1024 / 1024;
        return Err(unknown(path, format!("it is larger than {limit} MB")));
    }
    Ok(Some(data))
}

/// Makes sure that `path` belongs to the agent: it is one of `places` or inside of one, and no
/// link on the way leads out of there.
pub(crate) fn guard(path: &Path, places: &[PathBuf]) -> Result<(), AgentError> {
    let clean = |path: &Path| {
        path.is_absolute()
            && path
                .components()
                .all(|part| !matches!(part, Component::ParentDir | Component::CurDir))
    };
    let Some(place) = places
        .iter()
        .filter(|place| clean(place) && clean(path) && path.starts_with(place))
        .max_by_key(|place| place.components().count())
    else {
        return Err(unknown(path, "it is not one of the agent's own files"));
    };
    if look(path)?.is_some_and(|found| found.is_symlink()) && path != place {
        return Err(AgentError::Link(path.to_owned()));
    }
    // The nearest folder that is already there must really be inside of the agent's place.
    for folder in path.ancestors().skip(1) {
        if !folder.starts_with(place) {
            return Ok(());
        }
        let Some(found) = look(folder)? else {
            continue;
        };
        if found.is_file() {
            return Err(unknown(folder, "it is a file, but a folder was expected"));
        }
        let link = |_| AgentError::Link(folder.to_owned());
        let real_folder = fs::canonicalize(folder).map_err(link)?;
        let real_place = fs::canonicalize(place).map_err(link)?;
        return if real_folder.starts_with(real_place) {
            Ok(())
        } else {
            Err(AgentError::Link(folder.to_owned()))
        };
    }
    Ok(())
}

/// Makes a folder that only its owner can open, with all folders above it.
pub(crate) fn make_private_folder(path: &Path) -> io::Result<()> {
    // The real path of the folders that are already there. Windows can't create anything new
    // through a linked folder.
    let there = path.ancestors().skip(1).find(|folder| folder.is_dir());
    let mut real = PathBuf::new();
    let mut missing = path;
    if let Some(there) = there {
        real = fs::canonicalize(there)?;
        missing = path.strip_prefix(there).unwrap_or(path);
    }
    real.extend(missing);
    let mut folder = fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(real)
}

/// A file that is written next to the one it will replace. It vanishes again if it does not get
/// that far.
pub(crate) struct Temporary {
    path: PathBuf,
    target: PathBuf,
}

impl Temporary {
    /// Writes `data` into a new file in the folder of `target`. Nobody but its owner can read it,
    /// unless `like` is given: then it gets the owner, group and access rights of that file.
    pub fn write(target: &Path, data: &[u8], like: Option<&Metadata>) -> io::Result<Self> {
        let (temporary, mut file) = Self::create(target)?;
        file.write_all(data)?;
        if let Some(like) = like {
            share_access(&file, like)?;
        }
        file.sync_all()?;
        Ok(temporary)
    }

    fn create(target: &Path) -> io::Result<(Self, File)> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let invalid = || io::Error::from(ErrorKind::InvalidFilename);
        // The real path of the folder. Windows can't create a new file through a linked folder, and
        // this form has no limit of 260 characters there.
        let folder = fs::canonicalize(target.parent().ok_or_else(invalid)?)?;
        let target = folder.join(target.file_name().ok_or_else(invalid)?);
        let mut options = OpenOptions::new();
        // `create_new` never opens something that is already there, not even through a link.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut tries = 0;
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!(".mytopus-{}-{number}.tmp", std::process::id()));
            match options.open(&path) {
                Ok(file) => return Ok((Self { path, target }, file)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists && tries < 100 => tries += 1,
                Err(error) => return Err(error),
            }
        }
    }

    /// Moves the file to its place in one step.
    pub fn put(self) -> io::Result<()> {
        put_in_place(&self.path, &self.target)?;
        #[cfg(unix)]
        if let Some(folder) = self.target.parent() {
            // Makes the new name survive a power cut. Not all file systems can do that.
            let _ = File::open(folder).and_then(|folder| folder.sync_all());
        }
        Ok(())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // After a successful `put` there is nothing left to remove.
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn share_access(file: &File, like: &Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
    let own = file.metadata()?;
    if (own.uid(), own.gid()) != (like.uid(), like.gid()) {
        fchown(file, Some(like.uid()), Some(like.gid()))?;
    }
    file.set_permissions(fs::Permissions::from_mode(like.mode() & 0o7777))
}

/// On Windows, [`put_in_place`] takes care of the access rights.
#[cfg(not(unix))]
fn share_access(_file: &File, _like: &Metadata) -> io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
fn put_in_place(new: &Path, target: &Path) -> io::Result<()> {
    fs::rename(new, target)
}

/// A plain rename would give the file the access rights of the folder. Windows has a function that
/// lets the new content take over the rights (and the age) of the file it replaces.
#[cfg(windows)]
fn put_in_place(new: &Path, target: &Path) -> io::Result<()> {
    if fs::symlink_metadata(target).is_err_and(|error| error.kind() == ErrorKind::NotFound) {
        return fs::rename(new, target);
    }
    let (Some(new), Some(target)) = (new.to_str(), target.to_str()) else {
        return Err(ErrorKind::InvalidFilename.into());
    };
    winsafe::ReplaceFile(target, new, None, winsafe::co::REPLACEFILE::default())
        .map_err(|error| io::Error::from_raw_os_error(error.raw().cast_signed()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_real_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("ä b.txt");
        assert!(read(&file).unwrap().is_none());
        assert!(read(&file.join("below a missing file")).unwrap().is_none());
        fs::write(&file, "x").unwrap();
        assert_eq!(read(&file).unwrap().unwrap(), b"x");
        assert!(read(&file.join("below a file")).unwrap().is_none());
        assert!(matches!(
            read(folder.path()),
            Err(AgentError::Unknown { .. })
        ));
        let huge = File::create(folder.path().join("huge")).unwrap();
        huge.set_len(LARGEST_FILE as u64 + 1).unwrap();
        assert!(matches!(
            read(&folder.path().join("huge")),
            Err(AgentError::Unknown { .. })
        ));
    }

    #[test]
    fn a_temporary_file_vanishes_unless_it_is_used() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("a");
        drop(Temporary::write(&target, b"1", None).unwrap());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        for data in [b"1", b"2"] {
            let temporary = Temporary::write(&target, data, None).unwrap();
            assert_ne!(fs::read(&target).unwrap_or_default(), data);
            temporary.put().unwrap();
            assert_eq!(fs::read(&target).unwrap(), data);
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn long_paths_and_all_languages_work() {
        let folder = tempfile::tempdir().unwrap();
        let mut deep = folder.path().to_owned();
        for part in ["مجلد", "папка с пробелом", "フォルダー", "😀"] {
            deep.push(part.repeat(5));
            deep.push("long".repeat(20));
        }
        make_private_folder(&deep).unwrap();
        let target = deep.join("a.json");
        for data in [b"1", b"2"] {
            let temporary = Temporary::write(&target, data, None).unwrap();
            temporary.put().unwrap();
            assert_eq!(read(&target).unwrap().unwrap(), data);
        }
        guard(&target, &[folder.path().to_owned()]).unwrap();
    }
}
