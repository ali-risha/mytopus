//! Starting together with the computer.

use std::fs;
use std::path::{Path, PathBuf};

use auto_launch::{AutoLaunch, AutoLaunchBuilder, MacOSLaunchMode, WindowsEnableMode};
use mytopus_app::{Answer, ApiError, Code};
use mytopus_core::files;

use crate::texts;

/// The app gets this argument if the computer started it, and not a person.
pub const IN_BACKGROUND: &str = "--background";

/// The list of things that start with the computer.
pub enum Startup {
    /// The list of the system. The uninstaller for Windows takes the entry out of it too.
    System(AutoLaunch),
    /// For a made-up home there is only a file in it, because the system does not know such homes.
    MadeUp { file: PathBuf, program: PathBuf },
    /// The app is in a folder whose name can't be written into such a list.
    Impossible,
}

impl Startup {
    /// `program` is this app.
    pub fn of_the_system(program: &Path, identifier: &str) -> Self {
        let Some(program) = program.to_str() else {
            return Self::Impossible;
        };
        let entry = AutoLaunchBuilder::new()
            .set_app_name(texts::APP)
            .set_app_path(program)
            .set_args(&[IN_BACKGROUND])
            .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
            .set_macos_launch_mode(MacOSLaunchMode::LaunchAgent)
            .set_bundle_identifiers(&[identifier])
            .build();
        entry.map_or(Self::Impossible, Self::System)
    }

    pub fn made_up(home: &Path, program: &Path) -> Self {
        Self::MadeUp {
            file: home.join("starts-with-the-computer"),
            program: program.into(),
        }
    }

    /// Whether the app starts with the computer. The person can also change that in the settings
    /// of the system.
    pub fn is_on(&self) -> bool {
        match self {
            Self::System(entry) => entry.is_enabled().unwrap_or(false),
            Self::MadeUp { file, .. } => file.is_file(),
            Self::Impossible => false,
        }
    }

    pub fn set(&self, on: bool) -> Answer<()> {
        let result = match self {
            Self::System(entry) if on => entry.enable().ok(),
            Self::System(entry) => entry.disable().ok(),
            Self::MadeUp { file, program } if on => {
                let line = format!("{} {IN_BACKGROUND}", program.display());
                files::replace(file, line.as_bytes()).ok()
            }
            Self::MadeUp { file, .. } => files::remove(file).ok(),
            Self::Impossible => (!on).then_some(()),
        };
        result.ok_or_else(|| ApiError::new(Code::Internal, texts::START_FAILED))
    }

    /// The app was moved, for example into another folder. Then the entry would start nothing.
    pub fn repair(&self, program: &Path, noted: Option<&Path>) -> bool {
        let is_gone = noted.is_some_and(|old| old != program && !exists(old));
        is_gone && self.is_on() && self.set(true).is_ok()
    }
}

/// If it is not certain, for example because a disk is not connected, the entry stays.
fn exists(program: &Path) -> bool {
    fs::exists(program).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(home: &Path) -> String {
        fs::read_to_string(home.join("starts-with-the-computer")).unwrap()
    }

    #[test]
    fn can_be_turned_on_and_off() {
        let home = tempfile::tempdir().unwrap();
        let startup = Startup::made_up(home.path(), Path::new("/apps/mytopus-desktop"));
        assert!(!startup.is_on());
        startup.set(false).unwrap();
        for _ in 0..2 {
            startup.set(true).unwrap();
            assert!(startup.is_on());
            assert_eq!(read(home.path()), "/apps/mytopus-desktop --background");
        }
        startup.set(false).unwrap();
        assert!(!startup.is_on());
    }

    #[test]
    fn says_so_if_it_does_not_work() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("file"), "").unwrap();
        // The home is a file, so nothing can be written into it.
        let startup = Startup::made_up(&home.path().join("file"), Path::new("/a"));
        let problem = startup.set(true).unwrap_err();
        assert_eq!(problem.code, Code::Internal);
        assert_eq!(problem.message, texts::START_FAILED);
        assert!(!startup.is_on());
    }

    #[test]
    fn follows_the_app_only_if_the_old_one_is_gone() {
        let home = tempfile::tempdir().unwrap();
        let old = home.path().join("old");
        let new = home.path().join("new");
        fs::write(&old, "").unwrap();
        fs::write(&new, "").unwrap();
        Startup::made_up(home.path(), &old).set(true).unwrap();
        let written = read(home.path());

        let startup = Startup::made_up(home.path(), &new);
        assert!(!startup.repair(&new, None));
        assert!(!startup.repair(&new, Some(&new)));
        assert!(
            !startup.repair(&new, Some(&old)),
            "the old app is still there"
        );
        assert_eq!(read(home.path()), written);

        fs::remove_file(&old).unwrap();
        assert!(startup.repair(&new, Some(&old)));
        assert!(read(home.path()).starts_with(new.to_str().unwrap()));

        startup.set(false).unwrap();
        assert!(
            !startup.repair(&new, Some(&old)),
            "the person turned it off"
        );
        assert!(!startup.is_on());
    }

    #[test]
    fn never_pretends() {
        assert!(!Startup::Impossible.is_on());
        assert!(Startup::Impossible.set(true).is_err());
        assert!(Startup::Impossible.set(false).is_ok());
    }

    #[test]
    fn asks_the_system_for_the_right_thing() {
        // Nothing is written here: that would change the real list of this computer.
        let app = Path::new("/Apps/Mein Mytopus/mytopus-desktop");
        let Startup::System(entry) = Startup::of_the_system(app, "io.example.app") else {
            panic!("there is no entry");
        };
        assert_eq!(entry.get_app_name(), "Mytopus");
        assert_eq!(entry.get_app_path(), "/Apps/Mein Mytopus/mytopus-desktop");
        assert_eq!(entry.get_args(), ["--background"]);
    }
}
