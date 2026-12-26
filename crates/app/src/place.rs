//! Where the encrypted copy is kept, as the screens show it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mytopus_agents::Machine;
use mytopus_core::remote::Remote;
use mytopus_storage::{Place, cloud_folders};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::Places;
use crate::error::{Answer, ApiError, Code};

/// Name of the folder inside a cloud drive. It says what it is, because people will find it.
pub(crate) const COPY_FOLDER: &str = "Mytopus encrypted copy";
/// The file that every copy has.
const MARKER: &str = "mytopus.json";

/// A place as the screens write it, see `docs/app-api.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Shown {
    Folder {
        path: String,
    },
    Webdav {
        url: String,
        #[serde(default)]
        user: String,
        #[serde(default)]
        http_ok: bool,
    },
    S3 {
        endpoint: String,
        #[serde(default)]
        region: String,
        bucket: String,
        #[serde(default)]
        prefix: String,
        key_id: String,
    },
    Sftp {
        host: String,
        port: u16,
        user: String,
        #[serde(default)]
        path: String,
    },
}

impl From<&Place> for Shown {
    fn from(place: &Place) -> Self {
        match place.clone() {
            Place::Folder { path } => Self::Folder {
                path: path.display().to_string(),
            },
            Place::WebDav {
                url,
                user,
                allow_http,
            } => Self::Webdav {
                url,
                user,
                http_ok: allow_http,
            },
            Place::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                ..
            } => Self::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                key_id: access_key_id,
            },
            Place::Sftp {
                host,
                port,
                user,
                path,
                ..
            } => Self::Sftp {
                host,
                port,
                user,
                path,
            },
        }
    }
}

impl From<Shown> for Place {
    fn from(shown: Shown) -> Self {
        let clean = |text: String| text.trim().to_owned();
        match shown {
            Shown::Folder { path } => Self::Folder {
                path: PathBuf::from(clean(path)),
            },
            Shown::Webdav { url, user, http_ok } => Self::WebDav {
                url: clean(url),
                user: clean(user),
                allow_http: http_ok,
            },
            Shown::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                key_id,
            } => Self::S3 {
                endpoint: clean(endpoint),
                region: clean(region),
                bucket: clean(bucket),
                prefix: clean(prefix),
                access_key_id: clean(key_id),
                path_style: false,
            },
            Shown::Sftp {
                host,
                port,
                user,
                path,
            } => Self::Sftp {
                host: clean(host),
                port,
                user: clean(user),
                path: clean(path),
                identity_file: None,
            },
        }
    }
}

/// A place that Mytopus found by itself.
#[derive(Debug, Serialize)]
pub(crate) struct Suggestion {
    pub label: String,
    pub place: Shown,
    pub has_brain: bool,
}

/// The folders of cloud drives on this computer.
pub(crate) fn suggestions(machine: &Machine) -> Vec<Suggestion> {
    let vars = |name: &str| machine.var(name).map(Into::into);
    let folders = cloud_folders(&machine.home, &vars).into_iter();
    folders
        .map(|cloud| {
            let path = cloud.path.join(COPY_FOLDER);
            Suggestion {
                label: cloud.name,
                has_brain: path.join(MARKER).is_file(),
                place: Shown::Folder {
                    path: path.display().to_string(),
                },
            }
        })
        .collect()
}

/// A short name for a place, such as "OneDrive".
pub(crate) fn label(place: &Place, machine: &Machine) -> String {
    match place {
        Place::Folder { path } => {
            let vars = |name: &str| machine.var(name).map(Into::into);
            let clouds = cloud_folders(&machine.home, &vars);
            let cloud = clouds.into_iter().find(|c| path.starts_with(&c.path));
            cloud.map_or_else(|| path.display().to_string(), |c| c.name)
        }
        Place::WebDav { url, .. } => host(url).to_owned(),
        Place::S3 {
            endpoint, bucket, ..
        } => format!("{bucket} ({})", host(endpoint)),
        Place::Sftp { host, .. } => host.clone(),
    }
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // An address with a login in it is refused, but don't show one in any case.
    host.rsplit_once('@').map_or(host, |(_, host)| host)
}

/// The real folder for the copy inside the one the person picked.
///
/// People pick their OneDrive folder, not an empty one. The files of the copy must not lie
/// between their own files, so they get a folder of their own.
fn settle_folder(picked: &Path, places: &Places) -> Answer<PathBuf> {
    if !picked.is_absolute() {
        return Err(
            ApiError::invalid("This is not the full path of a folder.").hint(if cfg!(windows) {
                "A full path starts with a drive, such as D:\\Backup."
            } else {
                "A full path starts with a slash."
            }),
        );
    }
    // A folder that a suggestion named may not exist yet.
    let is_ours = picked.file_name().is_some_and(|name| name == COPY_FOLDER);
    let exists = match fs::metadata(picked) {
        Ok(found) if found.is_dir() => true,
        Ok(_) => return Err(ApiError::invalid("This is a file, not a folder.")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !is_ours || !picked.parent().is_some_and(Path::is_dir) {
                return Err(ApiError::new(Code::NotFound, "This folder does not exist.")
                    .hint("If it is on another drive, connect that drive first."));
            }
            false
        }
        Err(e) => return Err(ApiError::file(picked, &e)),
    };
    let folder = if is_ours || picked.join(MARKER).is_file() {
        picked.to_owned()
    } else {
        let inner = picked.join(COPY_FOLDER);
        let mut entries = fs::read_dir(picked).map_err(|e| ApiError::file(picked, &e))?;
        // Systems and cloud drives put hidden files into empty folders.
        let is_empty = exists
            && entries.all(|entry| {
                entry.is_ok_and(|e| {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    name.starts_with('.') || name == "desktop.ini"
                })
            });
        if is_empty && !inner.join(MARKER).is_file() {
            picked.to_owned()
        } else {
            inner
        }
    };
    let real = |path: &Path| {
        // The folder itself may not exist yet, so look at the closest one that does.
        let mut rest = Vec::new();
        let mut here = path;
        loop {
            if let Ok(found) = fs::canonicalize(here) {
                return rest.iter().rev().fold(found, |p: PathBuf, r| p.join(r));
            }
            let (Some(name), Some(parent)) = (here.file_name(), here.parent()) else {
                return path.to_owned();
            };
            rest.push(name.to_owned());
            here = parent;
        }
    };
    let new = real(&folder);
    for own in [&places.brain, &places.home] {
        let own = real(own);
        if new.starts_with(&own) || own.starts_with(&new) {
            return Err(
                ApiError::invalid("The copy can't be in the folder that it is a copy of.")
                    .hint("Choose a folder in a cloud drive, on another drive, or on a server."),
            );
        }
    }
    Ok(folder)
}

/// Bring what the person picked into its final form. Changes nothing on the disk.
pub(crate) fn settle(shown: Shown, places: &Places) -> Answer<Place> {
    let place = Place::from(shown);
    Ok(match place {
        Place::Folder { path } => Place::Folder {
            path: settle_folder(&path, places)?,
        },
        other => other,
    })
}

/// Whether everybody on the way can read along. An address without a beginning means `https`.
fn is_open(url: &str) -> bool {
    let url = url.trim_start().to_ascii_lowercase();
    url.starts_with("http://")
}

/// Whether two places are the same one, so that a password for the first fits the second.
pub(crate) fn same_login(a: &Place, b: &Place) -> bool {
    match (a, b) {
        (
            Place::WebDav {
                url: a, user: u, ..
            },
            Place::WebDav {
                url: b, user: v, ..
            },
        ) => host(a) == host(b) && is_open(a) == is_open(b) && u == v,
        (
            Place::S3 {
                endpoint: a,
                access_key_id: k,
                ..
            },
            Place::S3 {
                endpoint: b,
                access_key_id: l,
                ..
            },
        ) => host(a) == host(b) && is_open(a) == is_open(b) && k == l,
        _ => false,
    }
}

/// Where the storage keeps files of its own, for example the keys of servers.
pub(crate) fn state_folder(home: &Path) -> PathBuf {
    home.join("storage")
}

pub(crate) fn open(
    place: &Place,
    secret: Option<Zeroizing<String>>,
    home: &Path,
) -> Answer<Box<dyn Remote>> {
    Ok(mytopus_storage::open(place, secret, &state_folder(home))?)
}

#[cfg(test)]
mod tests {
    use mytopus_agents::Os;

    use super::*;

    fn places(root: &Path) -> Places {
        let home = root.join("user");
        fs::create_dir_all(home.join("Mytopus")).unwrap();
        Places {
            home: home.join(".mytopus"),
            brain: home.join("Mytopus"),
            machine: Machine {
                os: Os::Linux,
                home,
                vars: Default::default(),
            },
            program: root.join("mytopus"),
        }
    }

    #[test]
    fn the_copy_gets_its_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        let settle = |path: &Path| settle_folder(path, &places);

        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        fs::write(empty.join("desktop.ini"), "x").unwrap();
        assert_eq!(settle(&empty).unwrap(), empty);

        let cloud = dir.path().join("cloud");
        fs::create_dir(&cloud).unwrap();
        fs::write(cloud.join("holiday.jpg"), "x").unwrap();
        let inner = cloud.join(COPY_FOLDER);
        assert_eq!(settle(&cloud).unwrap(), inner);
        assert_eq!(settle(&inner).unwrap(), inner);
        assert!(!inner.exists());

        fs::write(cloud.join(MARKER), "{}").unwrap();
        assert_eq!(settle(&cloud).unwrap(), cloud);
    }

    #[test]
    fn bad_folders_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        let code = |path: &Path| settle_folder(path, &places).unwrap_err().code;
        assert_eq!(code(Path::new("copy")), Code::Invalid);
        assert_eq!(code(&dir.path().join("missing")), Code::NotFound);
        let missing = dir.path().join("missing").join(COPY_FOLDER);
        assert_eq!(code(&missing), Code::NotFound);
        assert_eq!(code(&places.brain), Code::Invalid);
        let inside = places.brain.join("copy");
        fs::create_dir(&inside).unwrap();
        assert_eq!(code(&inside), Code::Invalid);
        let file = dir.path().join("file");
        fs::write(&file, "x").unwrap();
        assert_eq!(code(&file), Code::Invalid);
        // The home folder itself is fine, because the copy gets its own folder in it.
        assert!(settle_folder(&places.machine.home, &places).is_ok());
    }

    #[test]
    fn a_password_is_only_kept_for_the_same_server() {
        let dav = |url: &str, user: &str| Place::WebDav {
            url: url.into(),
            user: user.into(),
            allow_http: false,
        };
        let old = dav("https://cloud.example/dav/a", "sam");
        assert!(same_login(&old, &dav("https://cloud.example/dav/b", "sam")));
        assert!(!same_login(&old, &dav("https://evil.example/dav/a", "sam")));
        assert!(!same_login(&old, &dav("http://cloud.example/dav/a", "sam")));
        assert!(!same_login(
            &old,
            &dav("https://cloud.example/dav/a", "kim")
        ));
        assert_eq!(host("https://me:pw@cloud.example/x"), "cloud.example");
    }

    #[test]
    fn places_look_as_in_the_contract() {
        let text =
            r#"{"type":"webdav","url":"https://x.example/dav","user":"sam","http_ok":false}"#;
        let shown: Shown = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&shown).unwrap(), text);
        assert_eq!(Shown::from(&Place::from(shown.clone())), shown);
        let text = r#"{"type":"s3","endpoint":"https://s3.example","region":"","bucket":"b","prefix":"","key_id":"k"}"#;
        let shown: Shown = serde_json::from_str(text).unwrap();
        assert_eq!(Shown::from(&Place::from(shown.clone())), shown);
        let text = r#"{"type":"sftp","host":"nas.example","port":22,"user":"sam","path":"brain"}"#;
        let shown: Shown = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&shown).unwrap(), text);
        assert_eq!(Shown::from(&Place::from(shown.clone())), shown);
    }
}
