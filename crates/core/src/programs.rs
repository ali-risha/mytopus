//! Programs of the system that Mytopus starts.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A program that belongs to the system, and must find what belongs to the system.
///
/// An `AppImage`, one of the ways to get the app on Linux, brings its own libraries along, and
/// names their folders in variables like `LD_LIBRARY_PATH`. Every program that the app starts would
/// inherit them, load the wrong libraries, and often end at once.
pub fn of_the_system(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if cfg!(target_os = "linux") {
        forget_our_own(&mut command, &env::vars_os().collect::<Vec<_>>());
    }
    command
}

/// Take everything that is in the folder of the `AppImage` out of the variables.
fn forget_our_own(command: &mut Command, variables: &[(OsString, OsString)]) {
    let own = variables.iter().find(|(name, _)| name == "APPDIR");
    let Some(own) = own.map(|(_, folder)| Path::new(folder)) else {
        return;
    };
    if own.parent().is_none() {
        // This is nothing, or the whole disk.
        return;
    }
    for (name, value) in variables {
        match without(value, own) {
            Some(rest) if rest.is_empty() => command.env_remove(name),
            Some(rest) => command.env(name, rest),
            None => continue,
        };
    }
}

/// What is left of a list of folders without the ones in `own`, or `None` if there are none of them.
fn without(list: &OsStr, own: &Path) -> Option<OsString> {
    let (ours, others): (Vec<PathBuf>, Vec<PathBuf>) =
        env::split_paths(list).partition(|folder| folder.starts_with(own));
    if ours.is_empty() {
        return None;
    }
    // Some programs take an empty name for the folder in which they were started.
    let others = others
        .iter()
        .filter(|folder| !folder.as_os_str().is_empty());
    env::join_paths(others).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(folders: &[&str]) -> OsString {
        env::join_paths(folders).unwrap()
    }

    /// What the program would get to see instead of these variables.
    fn changes(variables: &[(&str, OsString)]) -> Vec<(String, Option<OsString>)> {
        let mut command = Command::new("xdg-open");
        let variables: Vec<(OsString, OsString)> = variables
            .iter()
            .map(|(name, value)| (name.into(), value.clone()))
            .collect();
        forget_our_own(&mut command, &variables);
        let changes = command.get_envs();
        changes
            .map(|(name, value)| (name.to_str().unwrap().into(), value.map(Into::into)))
            .collect()
    }

    #[test]
    fn a_program_of_the_system_gets_nothing_of_the_app_image() {
        let own = "/tmp/.mount_Mytopus";
        let found = changes(&[
            ("APPDIR", own.into()),
            ("GTK_PATH", format!("{own}/usr/lib/gtk-3.0").into()),
            (
                "LD_LIBRARY_PATH",
                list(&["/tmp/.mount_Mytopus/usr/lib/", "", "/opt/my libs", ""]),
            ),
            ("PATH", list(&["/tmp/.mount_Mytopus/usr/bin", "/usr/bin"])),
            ("QT_PLUGIN_PATH", list(&["/tmp/.mount_Mytopus/a", ""])),
            // These have nothing to do with it.
            ("HOME", "/home/mia".into()),
            ("XDG_DATA_DIRS", list(&["/tmp/.mount_MytopusOther", ""])),
            ("EMPTY", "".into()),
        ]);
        assert_eq!(
            found,
            [
                ("APPDIR".into(), None),
                ("GTK_PATH".into(), None),
                ("LD_LIBRARY_PATH".into(), Some("/opt/my libs".into())),
                ("PATH".into(), Some("/usr/bin".into())),
                ("QT_PLUGIN_PATH".into(), None),
            ]
        );
    }

    #[test]
    fn without_an_app_image_nothing_changes() {
        let path = ("PATH", list(&["/usr/bin", "/bin"]));
        assert_eq!(changes(std::slice::from_ref(&path)), []);
        assert_eq!(changes(&[path.clone(), ("APPDIR", "".into())]), []);
        assert_eq!(changes(&[path, ("APPDIR", "/".into())]), []);
        let command = of_the_system("xdg-open");
        assert_eq!(command.get_program(), "xdg-open");
    }
}
