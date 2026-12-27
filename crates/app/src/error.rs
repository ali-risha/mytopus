//! Problems as the screens show them: a code for the program, and plain words for the person.

use std::io;
use std::path::Path;

use mytopus_agents::AgentError;
use mytopus_core::chats::ChatError;
use mytopus_core::folder::FolderError;
use mytopus_core::items::BrainError;
use mytopus_core::keychain::KeychainError;
use mytopus_core::keys::KeyError;
use mytopus_core::remote::RemoteError;
use mytopus_core::setup::SetupError;
use mytopus_core::store::StoreError;
use mytopus_core::sync::SyncError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// What to do if a brain has all the changes that it can have.
pub(crate) const FULL: &str = "Nothing on this computer is lost. Normal use takes many years to \
    get there, so somebody else could be behind it. Change the password of your storage. A new \
    brain can take over everything that this computer knows.";

/// The codes are explained in `docs/app-api.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Invalid,
    NotReady,
    NotFound,
    Changed,
    Exists,
    Secret,
    TooLarge,
    Wrong,
    Busy,
    Offline,
    Refused,
    Full,
    OtherBrain,
    AgentFile,
    NotAllowed,
    Newer,
    NoCopy,
    #[serde(other)]
    Internal,
}

/// Something that did not work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("{message}")]
pub struct ApiError {
    pub code: Code,
    /// What happened, in plain words.
    pub message: String,
    /// What to do next.
    pub hint: Option<String>,
}

pub type Answer<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
        }
    }

    /// Others have a key that this computer did not get. So it does not know what they have done.
    pub(crate) fn locked_out() -> Self {
        Self::new(
            Code::Changed,
            "This computer can't read the newest changes. It may have been removed from another \
             computer.",
        )
        .hint(
            "Open Mytopus on your other computers. If this one still belongs to your brain, they \
             give it the missing key by themselves. If this message comes on all of them, a \
             computer that was removed still writes to your storage. If that is not you, change \
             the password of the storage.",
        )
    }

    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::Invalid, message)
    }

    pub(crate) fn not_found() -> Self {
        Self::from(BrainError::NotFound)
    }

    /// A file or folder of this computer can't be used.
    pub(crate) fn file(path: &Path, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Self::new(Code::Full, "There is no space left on this computer.")
                    .hint("Free some space and try again. Nothing was lost.")
            }
            io::ErrorKind::PermissionDenied => Self::new(
                Code::Internal,
                format!("Mytopus may not use {}.", path.display()),
            )
            .hint("Another program may have it open. Close it and try again."),
            _ => Self::new(
                Code::Internal,
                format!("{} can't be used: {error}.", path.display()),
            ),
        }
    }
}

/// Bring a part of a message into the form of a sentence.
fn sentence(text: &str) -> String {
    let mut letters = text.trim().chars();
    let first = letters.next().map(char::to_uppercase);
    let mut text: String = first.into_iter().flatten().chain(letters).collect();
    if !text.ends_with(['.', '!', '?', '…']) {
        text.push('.');
    }
    text
}

const TRY_AGAIN: &str = "Please try again in a moment.";

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        let message = error.to_string();
        match error {
            StoreError::Io { path, source } => Self::file(&path, &source),
            StoreError::Missing => {
                Self::new(Code::NotReady, message).hint("Set up Mytopus in the app first.")
            }
            StoreError::Exists => Self::new(Code::Exists, message),
            StoreError::Damaged(path) => Self::new(
                Code::Internal,
                format!(
                    "The brain on this computer is damaged. This file can't be read: {}.",
                    path.display()
                ),
            )
            .hint(
                "Your other computers and the encrypted copy are not affected. You can set up \
                 this computer again from there.",
            ),
            StoreError::Busy => Self::new(Code::Busy, message),
            StoreError::Removed => Self::new(Code::NotAllowed, message)
                .hint("To use it here again, add this computer from another one."),
            StoreError::Newer => Self::new(Code::Newer, message),
            StoreError::WrongKey => Self::new(Code::Internal, message),
            StoreError::TooLarge => Self::new(Code::TooLarge, message),
            StoreError::TooMuch => Self::new(Code::TooLarge, message).hint(FULL),
            StoreError::ReadOnly => Self::new(Code::NotAllowed, message),
            StoreError::Replaced => Self::new(Code::Busy, message).hint(TRY_AGAIN),
        }
    }
}

impl From<BrainError> for ApiError {
    fn from(error: BrainError) -> Self {
        let message = error.to_string();
        match error {
            BrainError::Store(e) => e.into(),
            BrainError::NotFound | BrainError::NoArea => Self::new(Code::NotFound, message),
            BrainError::PersonOnly => Self::new(Code::NotAllowed, message),
            BrainError::Secret(_) => Self::new(Code::Secret, message)
                .hint("Remove it from the text, or keep it in a password manager."),
            BrainError::TooLarge(_) => Self::new(Code::TooLarge, message),
            BrainError::Changed => Self::new(Code::Changed, message)
                .hint("Look at the newest version first, then decide again."),
            BrainError::Exists(_) => {
                Self::new(Code::Exists, message).hint("Please choose another name.")
            }
            BrainError::ChangedAgain => Self::new(Code::Changed, message)
                .hint("Open it to see all its versions and change it there."),
            BrainError::Invalid(_) | BrainError::NotHereYet => Self::new(Code::Invalid, message),
        }
    }
}

impl From<RemoteError> for ApiError {
    fn from(error: RemoteError) -> Self {
        let message = sentence(&error.to_string());
        match error {
            RemoteError::Denied(_) => Self::new(Code::Refused, message)
                .hint("Check the user name and the password of the storage."),
            RemoteError::Unreachable(_) => Self::new(Code::Offline, message).hint(
                "Check the internet connection. Mytopus tries again by itself, and nothing is \
                 lost in the meantime.",
            ),
            RemoteError::TooLarge(_) => Self::new(Code::TooLarge, message),
            RemoteError::NotFound(_) => Self::new(Code::NotFound, message),
            RemoteError::AlreadyExists(_) => Self::new(Code::Exists, message),
            RemoteError::BadName(_) | RemoteError::Other(_) => Self::new(Code::Internal, message),
        }
    }
}

impl From<KeyError> for ApiError {
    fn from(error: KeyError) -> Self {
        Self::new(Code::Internal, sentence(&error.to_string()))
    }
}

impl From<KeychainError> for ApiError {
    fn from(error: KeychainError) -> Self {
        Self::new(Code::Internal, sentence(&error.to_string())).hint(
            "The keychain is where your computer keeps passwords. Unlock it or restart the \
             computer, then try again.",
        )
    }
}

impl From<SyncError> for ApiError {
    fn from(error: SyncError) -> Self {
        let message = error.to_string();
        match error {
            SyncError::Remote(e) => e.into(),
            SyncError::Store(e) => e.into(),
            SyncError::Key(e) => e.into(),
            SyncError::Io(_) => Self::new(Code::Internal, message),
            SyncError::OtherBrain => Self::new(Code::OtherBrain, message)
                .hint("Choose another place, or an empty folder."),
            SyncError::Incomplete => Self::new(Code::Busy, message).hint(
                "A cloud drive may still be copying files. Wait a few minutes and try again.",
            ),
            SyncError::Newer => Self::new(Code::Newer, message),
        }
    }
}

impl From<SetupError> for ApiError {
    fn from(error: SetupError) -> Self {
        let message = error.to_string();
        match error {
            SetupError::Store(e) => e.into(),
            SetupError::Keychain(e) => e.into(),
            SetupError::Sync(e) => e.into(),
            SetupError::Chats(e) => e.into(),
            SetupError::Ring(_) | SetupError::Io(_) => Self::new(Code::Internal, message),
            SetupError::KeyMissing => Self::new(Code::Internal, message).hint(
                "It was in the keychain of this computer. If it does not come back, set up this \
                 computer again with your recovery kit.",
            ),
            SetupError::NoBrain => Self::new(Code::NotFound, message)
                .hint("Choose the place that your other computer uses."),
            SetupError::WrongKit => Self::new(Code::Wrong, message).hint(
                "Check whether you have a newer recovery kit, or choose another place. If a cloud \
                 drive is still copying files, wait until it is done and try again. Keep this kit \
                 until you know for sure.",
            ),
            SetupError::Changed => Self::new(Code::Changed, message)
                .hint("Enter your recovery key again to see how it is now."),
            SetupError::Contradiction => Self::new(Code::Invalid, message).hint(
                "One of them has removed another one. Say that one of these two is gone, and add it \
                 again afterwards.",
            ),
            SetupError::NotLetIn => {
                Self::new(Code::Changed, message).hint("Start again to get a new code.")
            }
        }
    }
}

impl From<ChatError> for ApiError {
    fn from(error: ChatError) -> Self {
        let message = error.to_string();
        match error {
            ChatError::Store(e) => e.into(),
            ChatError::Remote(e) => e.into(),
            ChatError::Key(e) => e.into(),
            ChatError::Io(_) => Self::new(Code::Internal, message),
            ChatError::NoKey => Self::new(Code::Busy, message).hint(TRY_AGAIN),
            ChatError::NotFound => Self::new(Code::NotFound, message),
            ChatError::PersonOnly => Self::new(Code::NotAllowed, message),
        }
    }
}

impl From<FolderError> for ApiError {
    fn from(error: FolderError) -> Self {
        let message = error.to_string();
        match error {
            FolderError::Store(e) => e.into(),
            FolderError::Io { path, source } => Self::file(&path, &source),
            FolderError::Gone(_) => Self::new(Code::NotFound, message)
                .hint("Connect the drive again. Your brain itself is safe."),
            FolderError::TooMany => Self::new(Code::TooLarge, message)
                .hint("Move files that don't belong to Mytopus out of this folder."),
        }
    }
}

impl From<AgentError> for ApiError {
    fn from(error: AgentError) -> Self {
        let message = error.to_string();
        match error {
            AgentError::Changed(_) => Self::new(Code::Changed, message).hint(TRY_AGAIN),
            AgentError::Io { path, source } => Self::file(&path, &source),
            AgentError::Unknown { .. } => Self::new(Code::AgentFile, message).hint(
                "Open the file and check it, or start the agent once so that it repairs its own \
                 settings.",
            ),
            AgentError::Link(_) => Self::new(Code::AgentFile, message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences() {
        assert_eq!(sentence("the disk is full"), "The disk is full.");
        assert_eq!(sentence(" Done! "), "Done!");
        assert_eq!(sentence("über"), "Über.");
        assert_eq!(sentence(""), ".");
    }

    #[test]
    fn codes_are_written_as_in_the_contract() {
        let error = ApiError::new(Code::OtherBrain, "x");
        let text = serde_json::to_string(&error).unwrap();
        assert_eq!(text, r#"{"code":"other_brain","message":"x","hint":null}"#);
        let newer: ApiError =
            serde_json::from_str(r#"{"code":"from_the_future","message":"x","hint":null}"#)
                .unwrap();
        assert_eq!(newer.code, Code::Internal);
    }
}
