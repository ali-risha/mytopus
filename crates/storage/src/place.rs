//! Where a person keeps the copy of the brain.

use std::path::{Path, PathBuf};

use mytopus_core::remote::{Remote, RemoteError};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::folder::Folder;
use crate::s3::{S3, Settings};
use crate::webdav::WebDav;

/// Where the copy is kept. Never holds a password or secret key, so it may be saved in a plain
/// settings file. Try [`open`] before saving, because it refuses an address with a password in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Place {
    /// A folder on this computer, on a USB drive, on a network drive, or the folder of a cloud
    /// drive program. The folder must exist.
    Folder { path: PathBuf },
    /// A web folder. The secret is the password.
    #[serde(rename = "webdav")]
    WebDav {
        url: String,
        /// Empty if the web folder needs no login.
        #[serde(default)]
        user: String,
        /// Allow a connection without encryption, but only inside the own network.
        #[serde(default)]
        allow_http: bool,
    },
    /// A bucket of S3-compatible storage. The secret is the secret key.
    S3 {
        /// The address of the storage. If it starts with `http://`, it only works inside the own
        /// network.
        endpoint: String,
        /// Empty if the provider has no regions.
        #[serde(default)]
        region: String,
        bucket: String,
        /// The folder in the bucket. Empty for the bucket itself.
        #[serde(default)]
        prefix: String,
        access_key_id: String,
        /// Put the bucket behind the name of the server (`server/bucket`) and not before it
        /// (`bucket.server`). Where only this way can work, it is taken anyway.
        #[serde(default)]
        path_style: bool,
    },
}

/// Get a place ready for use. Only checks the settings and does not connect yet; use
/// [`check`](crate::check) to try the connection.
///
/// `secret` is the password or secret key. `state_dir` is a folder of this computer in which
/// Mytopus may keep small files of its own.
pub fn open(
    place: &Place,
    secret: Option<Zeroizing<String>>,
    state_dir: &Path,
) -> Result<Box<dyn Remote>, RemoteError> {
    let _ = state_dir;
    let secret = secret.as_ref().map(|secret| secret.as_str());
    match place {
        Place::Folder { path } => Ok(Box::new(Folder::open(path)?)),
        Place::WebDav {
            url,
            user,
            allow_http,
        } => Ok(Box::new(WebDav::open(url, user, secret, *allow_http)?)),
        Place::S3 {
            endpoint,
            region,
            bucket,
            prefix,
            access_key_id,
            path_style,
        } => {
            let settings = Settings {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                path_style: *path_style,
            };
            Ok(Box::new(S3::open(&settings, secret)?))
        }
    }
}
