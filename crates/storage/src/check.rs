//! Try a place for real before trusting it with the brain.

use std::thread;
use std::time::Duration;

use mytopus_core::remote::{Remote, RemoteError};

use crate::names;

/// The test file has a name of its own, which no other part of Mytopus uses.
const START: &str = "check-";

/// Create a small file, find it, read it back and delete it again. If this works, the place is
/// fit for use. The errors are written for people without technical knowledge.
pub fn check(remote: &dyn Remote) -> Result<(), RemoteError> {
    let id = names::random_id()?;
    let name = format!("{START}{id}.txt");
    // If the file stays behind, a person who finds it can see what it is.
    let text = format!("Mytopus made this file to test the connection. You can delete it. {id}\n");

    remote.put_new(&name, text.as_bytes())?;
    let result = check_file(remote, &name, text.as_bytes());
    let deleted = remote.delete(&name);
    result?;
    deleted.map_err(|error| after("files can be saved but not deleted there", &error))
}

fn check_file(remote: &dyn Remote, name: &str, data: &[u8]) -> Result<(), RemoteError> {
    let unreadable = "a file was saved there but could not be read again";
    match remote.get(name, data.len() as u64) {
        Ok(found) if found == data => {}
        Ok(_) => {
            return Err(RemoteError::Other(
                "a file that was saved there came back changed. This place is not safe".into(),
            ));
        }
        Err(error) => return Err(after(unreadable, &error)),
    }
    if !is_listed(remote, name, data.len() as u64)? {
        return Err(RemoteError::Other(
            "a file was saved there but does not show up in the list of files".into(),
        ));
    }
    match remote.put_new(name, b"second") {
        Err(RemoteError::AlreadyExists(_)) => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(RemoteError::Other(
            "this place replaces files that are already there. That is not safe for your brain"
                .into(),
        )),
    }
}

/// Some servers need a moment until a new file shows up in the list.
fn is_listed(remote: &dyn Remote, name: &str, size: u64) -> Result<bool, RemoteError> {
    for pause in [0, 1, 3] {
        thread::sleep(Duration::from_secs(pause));
        let files = remote
            .list(START)
            .map_err(|error| after("the list of files could not be read", &error))?;
        if files
            .iter()
            .any(|file| file.name == name && file.size == size)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn after(what: &str, error: &RemoteError) -> RemoteError {
    RemoteError::Other(format!("{what}: {error}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use mytopus_core::remote::RemoteFile;

    use super::*;

    /// A place in memory that can misbehave in different ways.
    #[derive(Default)]
    struct Memory {
        files: Mutex<BTreeMap<String, Vec<u8>>>,
        fault: &'static str,
    }

    impl Remote for Memory {
        fn describe(&self) -> String {
            "memory".into()
        }
        fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
            if self.fault == "list" {
                return Ok(Vec::new());
            }
            let files = self.files.lock().unwrap();
            Ok(files
                .iter()
                .filter(|(name, _)| name.starts_with(prefix))
                .map(|(name, data)| RemoteFile {
                    name: name.clone(),
                    size: data.len() as u64,
                })
                .collect())
        }
        fn get(&self, name: &str, _max: u64) -> Result<Vec<u8>, RemoteError> {
            match self.fault {
                "get" => Err(RemoteError::NotFound(name.into())),
                "change" => Ok(b"something else".to_vec()),
                _ => Ok(self.files.lock().unwrap()[name].clone()),
            }
        }
        fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
            if self.fault == "put" {
                return Err(RemoteError::Denied("the password was not accepted".into()));
            }
            let mut files = self.files.lock().unwrap();
            if files.contains_key(name) && self.fault != "replace" {
                return Err(RemoteError::AlreadyExists(name.into()));
            }
            files.insert(name.into(), data.into());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), RemoteError> {
            if self.fault == "delete" {
                return Err(RemoteError::Denied("you may not delete files".into()));
            }
            self.files.lock().unwrap().remove(name);
            Ok(())
        }
    }

    #[test]
    fn a_good_place_passes_and_is_left_clean() {
        let memory = Memory::default();
        check(&memory).unwrap();
        assert!(memory.files.lock().unwrap().is_empty());
    }

    #[test]
    fn every_fault_is_found_and_the_test_file_removed() {
        for (fault, words) in [
            ("put", "the password was not accepted"),
            ("get", "could not be read again"),
            ("change", "came back changed"),
            ("list", "does not show up"),
            ("replace", "replaces files"),
            ("delete", "not deleted"),
        ] {
            let memory = Memory {
                fault,
                ..Memory::default()
            };
            let error = check(&memory).unwrap_err().to_string();
            assert!(error.contains(words), "{fault}: {error}");
            let left = memory.files.lock().unwrap().len();
            assert_eq!(left, usize::from(fault == "delete"), "{fault}");
        }
    }
}
