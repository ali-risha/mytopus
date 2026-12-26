//! Names in the storage: checks, our own unfinished files, and walking through subfolders.

use std::mem;

use mytopus_core::remote::{RemoteError, RemoteFile, check_name};

/// More files than any brain needs. A broken or hostile server must not fill up the memory.
pub(crate) const MAX_FILES: usize = 200_000;
/// The real layout needs a handful of folders.
const MAX_FOLDERS: usize = 1_000;
/// No real file is larger than this (16 TiB). A server that claims larger ones could make the sum
/// of all sizes overflow.
const MAX_SIZE: u64 = 1 << 44;

/// Our unfinished files start with a dot, so [`check_name`] refuses them and no listing shows
/// them. They end with `.tmp`, because the programs of the usual cloud drives leave such files
/// alone. (Nextcloud does not even accept the better known ending `.part`.)
const UNFINISHED_START: &str = ".mytopus-";
const UNFINISHED_END: &str = ".tmp";

/// 32 hexadecimal digits that nobody can guess.
pub(crate) fn random_id() -> Result<String, RemoteError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| RemoteError::Other("this computer gave no random numbers".into()))?;
    Ok(hex(&bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a String can't fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A fresh name for a file that is still being written.
pub(crate) fn unfinished_name() -> Result<String, RemoteError> {
    Ok(unfinished_name_for(&random_id()?))
}

/// The same with a given id of 32 hexadecimal digits.
pub(crate) fn unfinished_name_for(id: &str) -> String {
    format!("{UNFINISHED_START}{id}{UNFINISHED_END}")
}

/// Is this one of our own unfinished files? Only those may ever be cleaned up.
pub(crate) fn is_unfinished(name: &str) -> bool {
    name.strip_prefix(UNFINISHED_START)
        .and_then(|rest| rest.strip_suffix(UNFINISHED_END))
        .is_some_and(|id| {
            id.len() == 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// Split `packs/1.age` into the folder `packs` and the file `1.age`. The top folder is "".
pub(crate) fn split(name: &str) -> (&str, &str) {
    name.rsplit_once('/').unwrap_or(("", name))
}

/// The other way round.
pub(crate) fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// The beginning of a name is fine if it is an allowed name or can grow into one.
pub(crate) fn check_prefix(prefix: &str) -> Result<(), RemoteError> {
    check_name(prefix).or_else(|error| check_name(&format!("{prefix}x")).map_err(|_| error))
}

/// Something inside a folder, as the storage reports it. The name is not checked yet.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    File { name: String, size: u64 },
    Folder { name: String },
}

impl Entry {
    pub(crate) fn name(&self) -> &str {
        match self {
            Entry::File { name, .. } | Entry::Folder { name } => name,
        }
    }
}

/// Collects all files whose name starts with a prefix, folder by folder.
///
/// Every name is checked here, so whatever a server claims, only simple names below our own
/// folder come out.
pub(crate) struct Collector<'a> {
    prefix: &'a str,
    /// Folders that nobody has listed yet. "" is the top.
    folders: Vec<String>,
    seen: usize,
    files: Vec<RemoteFile>,
}

impl<'a> Collector<'a> {
    pub(crate) fn new(prefix: &'a str) -> Result<Collector<'a>, RemoteError> {
        check_prefix(prefix)?;
        Ok(Collector {
            prefix,
            folders: vec![split(prefix).0.to_string()],
            seen: 1,
            files: Vec::new(),
        })
    }

    /// All folders that have to be listed next. None are left when this is empty.
    pub(crate) fn next_folders(&mut self) -> Vec<String> {
        mem::take(&mut self.folders)
    }

    /// Hand in what is in a folder.
    pub(crate) fn add(&mut self, folder: &str, entries: Vec<Entry>) -> Result<(), RemoteError> {
        for entry in entries {
            let name = join(folder, entry.name());
            if entry.name().contains('/') || check_name(&name).is_err() {
                continue;
            }
            match entry {
                Entry::File { size, .. } if name.starts_with(self.prefix) => {
                    self.files.push(RemoteFile { name, size });
                }
                Entry::Folder { .. } if format!("{name}/").starts_with(self.prefix) => {
                    self.seen += 1;
                    self.folders.push(name);
                }
                _ => {}
            }
        }
        if self.files.len() > MAX_FILES || self.seen > MAX_FOLDERS {
            return Err(too_many());
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Vec<RemoteFile> {
        tidy(self.files)
    }
}

/// Collect all files whose name starts with `prefix`. `list_folder` lists one folder ("" is the
/// top) and returns nothing for a folder that does not exist.
pub(crate) fn collect(
    prefix: &str,
    mut list_folder: impl FnMut(&str) -> Result<Vec<Entry>, RemoteError>,
) -> Result<Vec<RemoteFile>, RemoteError> {
    let mut found = Collector::new(prefix)?;
    while let Some(folder) = found.folders.pop() {
        found.add(&folder, list_folder(&folder)?)?;
    }
    Ok(found.finish())
}

/// Sorted, each name only once even if a server repeats itself, and no impossible sizes.
pub(crate) fn tidy(mut files: Vec<RemoteFile>) -> Vec<RemoteFile> {
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files.dedup_by(|a, b| a.name == b.name);
    for file in &mut files {
        file.size = file.size.min(MAX_SIZE);
    }
    files
}

pub(crate) fn too_many() -> RemoteError {
    RemoteError::Other(
        "there are far too many files in this place. Is it really the folder of your brain?".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Entry {
        Entry::File {
            name: name.into(),
            size: 1,
        }
    }

    fn folder(name: &str) -> Entry {
        Entry::Folder { name: name.into() }
    }

    /// A small made-up tree.
    fn tree(path: &str) -> Vec<Entry> {
        match path {
            "" => vec![
                file("mytopus.json"),
                file("Photo of a cat.jpg"),
                folder("packs"),
                folder("pair"),
                folder(".git"),
                folder(".."),
            ],
            "packs" => vec![file("b.age"), file("a.age"), file("a.age"), folder("old")],
            "packs/old" => vec![
                file("c.age"),
                file("../../escape.age"),
                file("not/directly/inside.age"),
                folder("not/directly"),
                file("/etc/passwd"),
                file(""),
            ],
            "pair" => vec![file("1.age"), file(".mytopus-1.tmp")],
            _ => Vec::new(),
        }
    }

    fn names(prefix: &str) -> Vec<String> {
        collect(prefix, |path| Ok(tree(path)))
            .unwrap()
            .into_iter()
            .map(|file| file.name)
            .collect()
    }

    #[test]
    fn walks_through_the_folders_that_can_match() {
        assert_eq!(
            names(""),
            [
                "mytopus.json",
                "packs/a.age",
                "packs/b.age",
                "packs/old/c.age",
                "pair/1.age"
            ]
        );
        assert_eq!(
            names("packs/"),
            ["packs/a.age", "packs/b.age", "packs/old/c.age"]
        );
        assert_eq!(names("packs/a"), ["packs/a.age"]);
        assert_eq!(names("packs/o"), ["packs/old/c.age"]);
        assert_eq!(names("pa").len(), 4);
        assert_eq!(names("myto"), ["mytopus.json"]);
        assert!(names("chats/").is_empty());
    }

    #[test]
    fn asks_only_for_folders_that_can_match() {
        let mut asked = Vec::new();
        collect("pair/", |path| {
            asked.push(path.to_string());
            Ok(tree(path))
        })
        .unwrap();
        assert_eq!(asked, ["pair"]);

        asked = Vec::new();
        collect("check-", |path| {
            asked.push(path.to_string());
            Ok(tree(path))
        })
        .unwrap();
        assert_eq!(asked, [""]);
    }

    #[test]
    fn a_strange_prefix_is_refused() {
        for bad in ["/", "../", "a//", "packs/../", "A", "é", "a b", ".git/"] {
            let answer = collect(bad, |_| Ok(Vec::new()));
            assert!(matches!(answer, Err(RemoteError::BadName(_))), "{bad:?}");
        }
    }

    #[test]
    fn endless_folders_end() {
        // A hostile server that shows two new folders in every folder.
        let answer = collect("", |_| Ok(vec![folder("a"), folder("b")]));
        assert!(matches!(answer, Err(RemoteError::Other(_))));
        // One new folder in every folder ends with the longest allowed name.
        assert_eq!(collect("", |_| Ok(vec![folder("a")])).unwrap(), []);
        // Too many files.
        let answer = collect("", |path| {
            let many = (0..=MAX_FILES).map(|n| file(&format!("{n}")));
            Ok(if path.is_empty() {
                many.collect()
            } else {
                Vec::new()
            })
        });
        assert!(matches!(answer, Err(RemoteError::Other(_))));
    }

    #[test]
    fn impossible_sizes_can_be_summed_up() {
        let huge = (0..1000).map(|n| Entry::File {
            name: format!("{n}.age"),
            size: u64::MAX,
        });
        let huge: Vec<_> = huge.collect();
        let mut answer = Some(huge);
        let files = collect("", |_| Ok(answer.take().unwrap_or_default())).unwrap();
        assert_eq!(files.len(), 1000);
        let sum = files
            .iter()
            .try_fold(0u64, |sum, f| sum.checked_add(f.size));
        assert!(sum.is_some());
        assert!(MAX_SIZE.checked_mul(MAX_FILES as u64).is_some());
    }

    #[test]
    fn our_unfinished_files_are_recognised() {
        let name = unfinished_name().unwrap();
        assert!(is_unfinished(&name), "{name}");
        assert!(check_name(&name).is_err());
        assert_ne!(name, unfinished_name().unwrap());
        for other in [
            "",
            ".mytopus-.tmp",
            ".mytopus-1.tmp",
            "mytopus.json",
            &name.replace(".tmp", ".txt"),
            &name.to_uppercase(),
            &format!("x{name}"),
            &name.replace(".mytopus-", ".mytopus-é"),
        ] {
            assert!(!is_unfinished(other), "{other}");
        }
    }
}
