//! Where this computer's secrets are kept: the keychain of the operating system, or a private
//! file on systems that have none.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;
use zeroize::Zeroizing;

use crate::files;
use crate::ids::{KeyId, hex};

const SERVICE: &str = "mytopus";
const MAX_SECRET: u64 = 16 << 10;

#[derive(Debug, Error)]
pub enum KeychainError {
    #[error("The keychain of this computer can't be used right now: {0}")]
    Unavailable(String),
    #[error("The key file can't be used: {0}")]
    File(#[from] io::Error),
}

/// Which kind of place is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainKind {
    /// Windows Credential Manager, macOS Keychain, or the Secret Service on Linux.
    System,
    /// A file that only this user can read.
    File,
}

/// Keeps short secrets by name.
pub trait Keychain: Send + Sync {
    fn kind(&self) -> KeychainKind;
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>, KeychainError>;
    fn set(&self, name: &str, secret: &str) -> Result<(), KeychainError>;
    fn delete(&self, name: &str) -> Result<(), KeychainError>;
}

/// Open the right keychain for this computer.
///
/// The choice is made once and written down in `keychain`, so that a keychain that is locked for
/// a moment gives an error instead of silently starting with empty key files.
pub fn open(home: &Path) -> Result<Box<dyn Keychain>, KeychainError> {
    let folder = home.join("secrets");
    let note = home.join("keychain");
    let forced = std::env::var_os("MYTOPUS_KEYSTORE").is_some_and(|v| v == "file");
    let known = files::read(&note, 100)?;
    let use_file = forced || known.as_deref().is_some_and(|k| k.starts_with(b"file"));
    if use_file {
        return Ok(Box::new(FileKeychain { folder }));
    }
    if known.is_none() {
        let works = SystemKeychain.probe();
        files::replace(&note, if works { b"system\n" } else { b"file\n" })?;
        if !works {
            return Ok(Box::new(FileKeychain { folder }));
        }
    }
    Ok(Box::new(SystemKeychain))
}

struct SystemKeychain;

impl SystemKeychain {
    fn entry(name: &str) -> Result<keyring::Entry, KeychainError> {
        keyring::Entry::new(SERVICE, name).map_err(problem)
    }

    /// Store, read and delete a test value.
    fn probe(&self) -> bool {
        let name = format!("test-{}", hex(&crate::ids::random_bytes::<8>()));
        let works = self.set(&name, "test").is_ok()
            && matches!(self.get(&name), Ok(Some(v)) if v.as_str() == "test");
        self.delete(&name).is_ok() && works
    }
}

fn problem(error: keyring::Error) -> KeychainError {
    // The error types of the library can hold the secret itself, so only name the kind.
    KeychainError::Unavailable(
        match error {
            keyring::Error::NoStorageAccess(_) => "it is locked or access was refused",
            keyring::Error::PlatformFailure(_) => "it does not answer",
            keyring::Error::TooLong(..) => "the entry is too long",
            _ => "it returned something unexpected",
        }
        .to_owned(),
    )
}

impl Keychain for SystemKeychain {
    fn kind(&self) -> KeychainKind {
        KeychainKind::System
    }

    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>, KeychainError> {
        match Self::entry(name)?.get_password() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(problem(e)),
        }
    }

    fn set(&self, name: &str, secret: &str) -> Result<(), KeychainError> {
        Self::entry(name)?.set_password(secret).map_err(problem)
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(problem(e)),
        }
    }
}

struct FileKeychain {
    folder: PathBuf,
}

impl FileKeychain {
    fn path(&self, name: &str) -> PathBuf {
        // A hash, so that any name is a safe file name.
        self.folder.join(KeyId::of(name.as_bytes()).as_str())
    }
}

impl Keychain for FileKeychain {
    fn kind(&self) -> KeychainKind {
        KeychainKind::File
    }

    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>, KeychainError> {
        let Some(data) = files::read(&self.path(name), MAX_SECRET)? else {
            return Ok(None);
        };
        let text = String::from_utf8(data)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the file is damaged"))?;
        Ok(Some(Zeroizing::new(text)))
    }

    fn set(&self, name: &str, secret: &str) -> Result<(), KeychainError> {
        Ok(files::replace(&self.path(name), secret.as_bytes())?)
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        Ok(files::remove(&self.path(name))?)
    }
}

/// A keychain in a file, whatever the computer has. For tests, and for people who ask for it.
pub fn in_file(home: &Path) -> Box<dyn Keychain> {
    Box::new(FileKeychain {
        folder: home.join("secrets"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_keychain() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        assert!(keychain.get("a/b").unwrap().is_none());
        keychain.set("a/b", "one").unwrap();
        keychain.set("a/b", "two").unwrap();
        keychain.set("../../c", "three").unwrap();
        assert_eq!(keychain.get("a/b").unwrap().unwrap().as_str(), "two");
        assert_eq!(
            in_file(dir.path())
                .get("../../c")
                .unwrap()
                .unwrap()
                .as_str(),
            "three"
        );
        assert_eq!(
            std::fs::read_dir(dir.path().join("secrets"))
                .unwrap()
                .count(),
            2
        );
        keychain.delete("a/b").unwrap();
        keychain.delete("a/b").unwrap();
        assert!(keychain.get("a/b").unwrap().is_none());
    }
}
