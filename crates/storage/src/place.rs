//! Where a person keeps the copy of the brain.

use std::path::{Path, PathBuf};

use mytopus_core::remote::{Remote, RemoteError};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::folder::Folder;
use crate::s3::{S3, Settings};
use crate::sftp::Sftp;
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
    /// A folder on a server that is reached through SFTP. There is no secret: the login needs an
    /// SSH key. Before the first use, the person has to confirm the key of the server, see
    /// [`HostKey`](crate::HostKey).
    Sftp {
        host: String,
        #[serde(default = "usual_ssh_port")]
        port: u16,
        user: String,
        /// The folder on the server. Without a slash at the beginning it starts at the folder of
        /// this user. It is made if it does not exist.
        #[serde(default)]
        path: String,
        /// The file with the SSH key. Without one, the SSH agent and the usual files are tried.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity_file: Option<PathBuf>,
    },
}

fn usual_ssh_port() -> u16 {
    22
}

/// Get a place ready for use. Only checks the settings and does not connect yet; use
/// [`check`](crate::check()) to try the connection.
///
/// `secret` is the password or secret key. `state_dir` is a private folder of this computer in
/// which Mytopus may keep files of its own. Only SFTP needs it: for the confirmed keys of servers,
/// and for encrypted files on their way.
pub fn open(
    place: &Place,
    secret: Option<Zeroizing<String>>,
    state_dir: &Path,
) -> Result<Box<dyn Remote>, RemoteError> {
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
        Place::Sftp {
            host,
            port,
            user,
            path,
            identity_file,
        } => {
            if secret.is_some_and(|secret| !secret.is_empty()) {
                return Err(RemoteError::Denied(
                    "SFTP works with a key file here, not with a password. Please leave the \
                     password empty and choose your SSH key"
                        .into(),
                ));
            }
            let key_file = identity_file.as_deref();
            let sftp = Sftp::open(host, *port, user, path, key_file, state_dir)?;
            Ok(Box::new(sftp))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Place {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn places_are_saved_and_read() {
        let folder = if cfg!(windows) {
            r"D:\Backup é"
        } else {
            "/media/Backup é"
        };
        let places = [
            Place::Folder {
                path: folder.into(),
            },
            Place::WebDav {
                url: "https://cloud.example.org/dav".into(),
                user: "anna".into(),
                allow_http: false,
            },
            Place::S3 {
                endpoint: "https://s3.example.org".into(),
                region: "eu-test-1".into(),
                bucket: "brain".into(),
                prefix: "Mytopus".into(),
                access_key_id: "invented".into(),
                path_style: true,
            },
            Place::Sftp {
                host: "nas.example".into(),
                port: 2222,
                user: "anna".into(),
                path: "Mytopus".into(),
                identity_file: Some(folder.into()),
            },
        ];
        for place in places {
            let json = serde_json::to_string(&place).unwrap();
            assert_eq!(read(&json), place, "{json}");
        }
    }

    /// Settings that were saved once must still be understood by later versions.
    #[test]
    fn the_saved_form_stays_the_same() {
        assert_eq!(
            read(r#"{"kind":"webdav","url":"https://cloud.example.org"}"#),
            Place::WebDav {
                url: "https://cloud.example.org".into(),
                user: String::new(),
                allow_http: false,
            }
        );
        assert_eq!(
            read(r#"{"kind":"s3","endpoint":"s3.example.org","bucket":"b","access_key_id":"x"}"#),
            Place::S3 {
                endpoint: "s3.example.org".into(),
                region: String::new(),
                bucket: "b".into(),
                prefix: String::new(),
                access_key_id: "x".into(),
                path_style: false,
            }
        );
        let sftp = r#"{"kind":"sftp","host":"nas.example","port":22,"user":"anna","path":""}"#;
        assert_eq!(serde_json::to_string(&read(sftp)).unwrap(), sftp);
        assert_eq!(
            read(r#"{"kind":"sftp","host":"nas.example","user":"anna"}"#),
            read(sftp)
        );
        assert!(matches!(
            read(r#"{"kind":"folder","path":"x"}"#),
            Place::Folder { .. }
        ));
    }

    #[test]
    fn a_password_for_sftp_is_refused_and_not_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let place = read(r#"{"kind":"sftp","host":"nas.example","user":"anna"}"#);
        let open = |secret: &str| open(&place, Some(Zeroizing::new(secret.into())), dir.path());
        let error = open("hidden").err().unwrap().to_string();
        assert!(error.contains("key file"), "{error}");
        assert!(!error.contains("hidden"), "{error}");
        assert_eq!(
            open("").unwrap().describe(),
            "home folder of anna on nas.example (SFTP)"
        );
    }
}
