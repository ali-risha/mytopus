//! Find the folders that the programs of cloud drives keep up to date, so that a person can pick
//! one from a list.
//!
//! Only looks at the places where these programs put their folders by default, or where they
//! write down where the folder is. A folder somewhere else can still be chosen by hand.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// A folder that the program of a cloud drive keeps up to date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudFolder {
    /// For people, such as `OneDrive` or `Google Drive (anna@example.org)`.
    pub name: String,
    pub path: PathBuf,
}

/// Dropbox writes down in this file where its folders are.
const DROPBOX_INFO: &str = "info.json";
const DROPBOX_INFO_MAX: u64 = 100_000;

/// Folders in the home folder that have the same name on every computer.
const IN_HOME: &[(&str, &str)] = &[
    (
        "iCloud Drive",
        "Library/Mobile Documents/com~apple~CloudDocs",
    ),
    ("iCloud Drive", "iCloudDrive"),
    ("iCloud Drive", "iCloud Drive"),
    ("OneDrive", "OneDrive"),
    ("Dropbox", "Dropbox"),
    ("Box", "Box"),
    ("Nextcloud", "Nextcloud"),
    ("ownCloud", "ownCloud"),
];

/// Google Drive names the folder with a person's own files in the language of the computer.
const GOOGLE_MY_DRIVE: &[&str] = &[
    "My Drive",
    "Meine Ablage",
    "Mon Drive",
    "Mi unidad",
    "Il mio Drive",
    "Meu Drive",
    "O meu disco",
    "Mijn Drive",
    "Min enhet",
    "Mit drev",
    "Min disk",
    "Oma Drive",
    "Mój dysk",
    "Můj disk",
    "Môj disk",
    "Saját meghajtó",
    "Contul meu Drive",
    "Drive'ım",
    "Το Drive μου",
    "Мой диск",
    "Мій диск",
    "האחסון שלי",
    "ملفاتي",
    "मेरी ड्राइव",
    "ไดรฟ์ของฉัน",
    "Drive của tôi",
    "Drive Saya",
    "マイドライブ",
    "내 드라이브",
    "我的云端硬盘",
    "我的雲端硬碟",
];

/// The cloud drive folders on this computer. `home` is the home folder of the person, and `vars`
/// looks up environment variables.
pub fn cloud_folders(home: &Path, vars: &dyn Fn(&str) -> Option<OsString>) -> Vec<CloudFolder> {
    // Google Drive for Windows shows the files as a drive of its own, by default this one.
    let google_drive = cfg!(windows).then_some(Path::new(r"G:\"));
    find(home, vars, google_drive)
}

fn find(
    home: &Path,
    vars: &dyn Fn(&str) -> Option<OsString>,
    google_drive: Option<&Path>,
) -> Vec<CloudFolder> {
    let mut found = Found::default();
    let var = |name: &str| vars(name).map(PathBuf::from);

    // OneDrive on Windows tells where its folders are.
    for name in ["OneDriveConsumer", "OneDriveCommercial", "OneDrive"] {
        if let Some(path) = var(name) {
            let folder = path.file_name().unwrap_or_default().to_string_lossy();
            // The folder of a company is called `OneDrive - Company`.
            let label = if folder.starts_with("OneDrive") {
                folder.into_owned()
            } else {
                "OneDrive".into()
            };
            found.add(label, path);
        }
    }
    for info in [
        var("APPDATA").map(|path| path.join("Dropbox")),
        var("LOCALAPPDATA").map(|path| path.join("Dropbox")),
        Some(home.join(".dropbox")),
    ] {
        if let Some(info) = info {
            found.add_dropbox(&info.join(DROPBOX_INFO));
        }
    }
    found.add_mac_cloud_storage(&home.join("Library").join("CloudStorage"));
    if let Some(drive) = google_drive {
        found.add_google("Google Drive".into(), drive);
    }
    // Google Drive can also keep a full copy of the files in the home folder.
    found.add_google("Google Drive".into(), home);
    for (name, path) in IN_HOME {
        found.add((*name).into(), home.join(path));
    }
    found.0.into_iter().map(|(_, folder)| folder).collect()
}

/// The folders so far, each with its real path, so that no folder is offered twice.
#[derive(Default)]
struct Found(Vec<(PathBuf, CloudFolder)>);

impl Found {
    fn add(&mut self, name: String, path: PathBuf) {
        if !path.is_absolute() || !path.is_dir() {
            return;
        }
        let real = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if self.0.iter().all(|(known, _)| *known != real) {
            self.0.push((real, CloudFolder { name, path }));
        }
    }

    fn add_dropbox(&mut self, info: &Path) {
        let mut text = Vec::new();
        let read =
            File::open(info).and_then(|file| file.take(DROPBOX_INFO_MAX).read_to_end(&mut text));
        let Ok(Value::Object(accounts)) = read
            .map_err(|_| ())
            .and_then(|_| serde_json::from_slice(&text).map_err(|_| ()))
        else {
            return;
        };
        for (kind, account) in &accounts {
            if let Some(path) = account.get("path").and_then(Value::as_str) {
                let name = if kind == "personal" {
                    "Dropbox"
                } else {
                    "Dropbox (work)"
                };
                self.add(name.into(), PathBuf::from(path));
            }
        }
    }

    /// Newer versions of macOS keep all cloud drives in one folder, with names such as
    /// `OneDrive-Personal` or `GoogleDrive-anna@example.org`.
    fn add_mac_cloud_storage(&mut self, storage: &Path) {
        let mut entries: Vec<_> = fs::read_dir(storage)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            // Files that a company shares are no place for a private brain.
            .filter(|name| !name.starts_with('.') && !name.starts_with("OneDrive-SharedLibraries"))
            .collect();
        entries.sort();
        for entry in entries {
            let path = storage.join(&entry);
            let (program, account) = entry.split_once('-').unwrap_or((&entry, ""));
            let program = match program {
                "GoogleDrive" => "Google Drive",
                "ProtonDrive" => "Proton Drive",
                other => other,
            };
            let name = if account.is_empty() || account == "Personal" || account == program {
                program.to_string()
            } else {
                format!("{program} ({account})")
            };
            if program == "Google Drive" {
                self.add_google(name, &path);
            } else {
                self.add(name, path);
            }
        }
    }

    /// A person's own files in Google Drive are one level down, next to those shared by others.
    fn add_google(&mut self, name: String, top: &Path) {
        // Asking once is enough if the drive letter belongs to a computer that is switched off.
        if !top.is_dir() {
            return;
        }
        for own in GOOGLE_MY_DRIVE {
            self.add(name.clone(), top.join(own));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tempfile::TempDir;

    use super::*;

    /// A made-up computer.
    struct Computer {
        dir: TempDir,
        vars: HashMap<String, OsString>,
    }

    impl Computer {
        fn new(folders: &[&str]) -> Computer {
            let dir = tempfile::tempdir().unwrap();
            for folder in folders {
                fs::create_dir_all(dir.path().join(folder)).unwrap();
            }
            Computer {
                dir,
                vars: HashMap::new(),
            }
        }

        fn path(&self, path: &str) -> PathBuf {
            path.split('/')
                .fold(self.dir.path().into(), |all, part| all.join(part))
        }

        fn var(&mut self, name: &str, path: &str) {
            let path = self.path(path).into_os_string();
            self.vars.insert(name.into(), path);
        }

        fn dropbox(&self, file: &str, accounts: &[(&str, &str)]) {
            let mut info = serde_json::Map::new();
            for (kind, path) in accounts {
                let path = self.path(path);
                info.insert((*kind).into(), serde_json::json!({"path": path, "host": 1}));
            }
            let file = self.path(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, Value::Object(info).to_string()).unwrap();
        }

        /// Found folders as pairs of name and path inside the made-up computer.
        fn find(&self) -> Vec<(String, String)> {
            let google = self.path("G");
            find(
                &self.path("home"),
                &|name| self.vars.get(name).cloned(),
                Some(&google),
            )
            .into_iter()
            .map(|folder| {
                let path = folder.path.strip_prefix(self.dir.path()).unwrap();
                let path = path.to_str().unwrap().replace('\\', "/");
                (folder.name, path)
            })
            .collect()
        }
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(name, path)| ((*name).into(), (*path).into()))
            .collect()
    }

    #[test]
    fn a_windows_computer() {
        let mut pc = Computer::new(&[
            "home/OneDrive",
            "home/OneDrive - Example Company",
            "D/My Dropbox",
            "D/Team Dropbox/Anna",
            "G/Meine Ablage",
            "G/Geteilte Ablagen",
            "home/iCloudDrive",
            "home/Nextcloud",
            "home/Documents",
        ]);
        pc.var("OneDrive", "home/OneDrive");
        pc.var("OneDriveConsumer", "home/OneDrive");
        pc.var("OneDriveCommercial", "home/OneDrive - Example Company");
        pc.var("APPDATA", "home/AppData/Roaming");
        pc.var("LOCALAPPDATA", "home/AppData/Local");
        pc.dropbox(
            "home/AppData/Local/Dropbox/info.json",
            &[
                ("personal", "D/My Dropbox"),
                ("business", "D/Team Dropbox/Anna"),
            ],
        );
        assert_eq!(
            pc.find(),
            pairs(&[
                ("OneDrive", "home/OneDrive"),
                (
                    "OneDrive - Example Company",
                    "home/OneDrive - Example Company"
                ),
                ("Dropbox", "D/My Dropbox"),
                ("Dropbox (work)", "D/Team Dropbox/Anna"),
                ("Google Drive", "G/Meine Ablage"),
                ("iCloud Drive", "home/iCloudDrive"),
                ("Nextcloud", "home/Nextcloud"),
            ])
        );
    }

    #[test]
    fn a_mac() {
        let mac = Computer::new(&[
            "home/Library/CloudStorage/OneDrive-Personal",
            "home/Library/CloudStorage/OneDrive-ExampleCompany",
            "home/Library/CloudStorage/OneDrive-SharedLibraries-ExampleCompany",
            "home/Library/CloudStorage/GoogleDrive-anna@example.org/My Drive",
            "home/Library/CloudStorage/GoogleDrive-anna@example.org/Shared drives",
            "home/Library/CloudStorage/GoogleDrive-empty@example.org",
            "home/Library/CloudStorage/Dropbox",
            "home/Library/CloudStorage/Box-Box",
            "home/Library/CloudStorage/.Trash",
            "home/Library/Mobile Documents/com~apple~CloudDocs",
        ]);
        mac.dropbox(
            "home/.dropbox/info.json",
            &[("personal", "home/Library/CloudStorage/Dropbox")],
        );
        let storage = "home/Library/CloudStorage";
        let mut found = mac.find();
        found.sort();
        assert_eq!(
            found,
            pairs(&[
                ("Box", &format!("{storage}/Box-Box")),
                ("Dropbox", &format!("{storage}/Dropbox")),
                (
                    "Google Drive (anna@example.org)",
                    &format!("{storage}/GoogleDrive-anna@example.org/My Drive")
                ),
                ("OneDrive", &format!("{storage}/OneDrive-Personal")),
                (
                    "OneDrive (ExampleCompany)",
                    &format!("{storage}/OneDrive-ExampleCompany")
                ),
                (
                    "iCloud Drive",
                    "home/Library/Mobile Documents/com~apple~CloudDocs"
                ),
            ])
        );
    }

    #[test]
    fn a_linux_computer() {
        let pc = Computer::new(&["home/Dropbox", "home/Nextcloud", "home/ownCloud"]);
        pc.dropbox("home/.dropbox/info.json", &[("personal", "home/Dropbox")]);
        assert_eq!(
            pc.find(),
            pairs(&[
                ("Dropbox", "home/Dropbox"),
                ("Nextcloud", "home/Nextcloud"),
                ("ownCloud", "home/ownCloud"),
            ])
        );
    }

    #[test]
    fn what_is_not_there_is_not_offered() {
        let mut pc = Computer::new(&["home"]);
        assert_eq!(pc.find(), []);
        // A program that was removed leaves its settings behind.
        pc.var("OneDrive", "home/OneDrive");
        pc.dropbox("home/.dropbox/info.json", &[("personal", "home/Dropbox")]);
        // A file is not a folder.
        fs::write(pc.path("home/Nextcloud"), b"x").unwrap();
        assert_eq!(pc.find(), []);
        // Empty or unfinished paths.
        pc.vars.insert("OneDrive".into(), OsString::new());
        pc.vars.insert("OneDriveConsumer".into(), "..".into());
        assert_eq!(pc.find(), []);
    }

    #[test]
    fn a_broken_dropbox_file_does_no_harm() {
        let pc = Computer::new(&["home/.dropbox", "home/Nextcloud"]);
        let huge = format!("{{\"personal\":\"{}\"}}", "x".repeat(200_000));
        let deep = "[".repeat(50_000);
        for text in [
            "",
            "{",
            "null",
            "[1]",
            "\u{0}",
            r#"{"personal":1,"business":{"path":7}}"#,
            r#"{"personal":{"path":"Dropbox"}}"#,
            r#"{"personal":{"path":"\u0000"}}"#,
            &huge,
            &deep,
        ] {
            fs::write(pc.path("home/.dropbox/info.json"), text).unwrap();
            assert_eq!(pc.find(), pairs(&[("Nextcloud", "home/Nextcloud")]));
        }
    }

    // On Windows this would look at a real drive of the computer that runs the tests.
    #[cfg(not(windows))]
    #[test]
    fn the_public_function_uses_what_it_is_given() {
        let pc = Computer::new(&["home/Nextcloud"]);
        let home = pc.path("home");
        let expected = CloudFolder {
            name: "Nextcloud".into(),
            path: home.join("Nextcloud"),
        };
        assert_eq!(cloud_folders(&home, &|_| None), [expected]);
    }
}
