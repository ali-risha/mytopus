//! Where things are on a computer. Connectors never ask the system directly, so tests can hand
//! them a made-up computer in a temporary folder.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The operating system whose rules a connector should follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

/// One computer, or a made-up one for tests.
#[derive(Debug, Clone)]
pub struct Machine {
    pub os: Os,
    pub home: PathBuf,
    /// Environment variables. Only what is in here is ever used.
    pub vars: BTreeMap<String, String>,
}

impl Machine {
    /// The computer this program runs on. `MYTOPUS_USER_HOME` replaces the home folder, and then
    /// all other variables are ignored, so a test can never reach a real agent's files.
    pub fn this_computer() -> Option<Self> {
        let os = if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        };
        if let Some(home) = std::env::var_os("MYTOPUS_USER_HOME").filter(|h| !h.is_empty()) {
            return Some(Self {
                os,
                home: PathBuf::from(home),
                vars: BTreeMap::new(),
            });
        }
        let home = std::env::home_dir().filter(|h| h.is_absolute())?;
        let vars = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        Some(Self { os, home, vars })
    }

    /// A variable that is set and not empty.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars
            .get(name)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// The folder named by a variable, or else a folder inside the home folder.
    pub fn dir(&self, var: &str, default: &str) -> PathBuf {
        match self.var(var).map(PathBuf::from).filter(|p| p.is_absolute()) {
            Some(path) => path,
            None => self.home.join(default),
        }
    }

    /// Where programs keep settings: `%APPDATA%`, `~/Library/Application Support` or `~/.config`.
    pub fn app_config(&self) -> PathBuf {
        match self.os {
            Os::Windows => self.dir("APPDATA", "AppData/Roaming"),
            Os::Mac => self.home.join("Library/Application Support"),
            Os::Linux => self.dir("XDG_CONFIG_HOME", ".config"),
        }
    }

    /// Where programs keep data: `%LOCALAPPDATA%`, `~/Library/Application Support` or
    /// `~/.local/share`.
    pub fn app_data(&self) -> PathBuf {
        match self.os {
            Os::Windows => self.dir("LOCALAPPDATA", "AppData/Local"),
            Os::Mac => self.home.join("Library/Application Support"),
            Os::Linux => self.dir("XDG_DATA_HOME", ".local/share"),
        }
    }
}
