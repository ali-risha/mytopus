//! What Mytopus needs from a storage place.
//!
//! Everything handed to a [`Remote`] is already encrypted, except the small marker file
//! `mytopus.json`. Backends live in the `mytopus-storage` crate.

use thiserror::Error;

/// Longest file name a backend must accept.
pub const MAX_NAME: usize = 120;

/// One file in the storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    /// Name relative to the Mytopus folder, with forward slashes, such as `packs/3f2a.age`.
    pub name: String,
    pub size: u64,
}

/// What went wrong. Messages must never contain passwords, keys or signed web addresses.
#[derive(Debug, Error)]
pub enum RemoteError {
    #[error("the file {0} is not in the storage")]
    NotFound(String),
    #[error("the file {0} already exists in the storage")]
    AlreadyExists(String),
    #[error("the file {0} is larger than allowed")]
    TooLarge(String),
    #[error("the storage refused the login: {0}")]
    Denied(String),
    #[error("the storage can't be reached: {0}")]
    Unreachable(String),
    #[error("the name {0:?} is not allowed in the storage")]
    BadName(String),
    #[error("{0}")]
    Other(String),
}

/// A place that can hold files. Files are never changed after they were created.
pub trait Remote: Send + Sync {
    /// Short description for messages, for example `folder D:\Backup`. No secrets.
    fn describe(&self) -> String;

    /// All complete files whose name starts with `prefix` (such as `packs/`), in any order.
    /// Unfinished uploads and foreign files with names that [`check_name`] refuses are left out.
    /// A folder that does not exist yet counts as empty.
    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError>;

    /// The whole file. Fails with [`RemoteError::TooLarge`] before reading more than `max` bytes.
    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError>;

    /// Create a new file. If the name exists, fail with [`RemoteError::AlreadyExists`] and leave
    /// the old file alone. Other devices must never see a half-written file under `name`.
    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError>;

    /// Delete a file. Deleting a file that is not there is fine.
    fn delete(&self, name: &str) -> Result<(), RemoteError>;
}

/// Accept only simple relative names: lower-case letters, digits, `.`, `_`, `-` and `/`.
/// No empty parts, no part that starts or ends with a dot, at most [`MAX_NAME`] bytes.
pub fn check_name(name: &str) -> Result<(), RemoteError> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME
        && name.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        });
    if ok {
        Ok(())
    } else {
        Err(RemoteError::BadName(name.chars().take(80).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for good in ["mytopus.json", "packs/0a1b.age", "pair/x-1/offer_2.age"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        let long = "a".repeat(MAX_NAME + 1);
        for bad in [
            "", "/a", "a/", "a//b", "../a", "a/../b", ".hidden", "a.", "A.age", "a\\b", "c:a",
            "a b", "a\0b", "é", &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
