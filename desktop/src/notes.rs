//! What the app remembers about itself in `desktop.json`: where its window was, and the like.
//! Nothing here is important, so a damaged file is simply begun anew.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use mytopus_core::files;
use serde::{Deserialize, Serialize};

use crate::bounds::Bounds;

const MOST: u64 = 64 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub window: Option<Bounds>,
    /// The person knows that the app keeps working without its window.
    pub told_that_it_stays: bool,
    /// The program that starts with the computer.
    pub starts: Option<PathBuf>,
}

/// The notes in memory and in their file.
pub struct Notebook {
    file: PathBuf,
    notes: Mutex<Notes>,
}

impl Notebook {
    pub fn open(home: &Path) -> Self {
        let file = home.join("desktop.json");
        let notes = files::read(&file, MOST).ok().flatten();
        let notes = notes.and_then(|data| serde_json::from_slice(&data).ok());
        Self {
            file,
            notes: Mutex::new(notes.unwrap_or_default()),
        }
    }

    pub fn read(&self) -> Notes {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// If the file can't be written, for example on a full disk, the notes last until the app
    /// ends. That is not worth a message.
    pub fn change(&self, change: impl FnOnce(&mut Notes)) {
        let mut notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        let before = notes.clone();
        change(&mut notes);
        if *notes != before
            && let Ok(data) = serde_json::to_vec_pretty(&*notes)
        {
            let _ = files::replace(&self.file, &data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounds::Size;

    const WINDOW: Bounds = Bounds {
        x: -5,
        y: 7,
        size: Size {
            width: 900.5,
            height: 700.25,
        },
        is_maximized: true,
    };

    #[test]
    fn remembers_across_starts() {
        let home = tempfile::tempdir().unwrap();
        let program = PathBuf::from("/Programme/Kraken ö 触手/mytopus");
        let notebook = Notebook::open(home.path());
        assert_eq!(notebook.read(), Notes::default());
        notebook.change(|n| n.window = Some(WINDOW));
        notebook.change(|n| n.told_that_it_stays = true);
        notebook.change(|n| n.starts = Some(program.clone()));
        let expected = Notes {
            window: Some(WINDOW),
            told_that_it_stays: true,
            starts: Some(program),
        };
        assert_eq!(notebook.read(), expected);
        assert_eq!(Notebook::open(home.path()).read(), expected);
    }

    #[test]
    fn begins_anew_if_the_file_is_damaged() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("desktop.json");
        let long = format!(
            "{{\"told_that_it_stays\":true,\"x\":\"{}\"}}",
            "a".repeat(70_000)
        );
        for damaged in [
            "",
            "{",
            "[]",
            "null",
            "{\"window\":{\"x\":1e99}}",
            "\u{0}\u{0}",
            &long,
        ] {
            std::fs::write(&file, damaged).unwrap();
            let notebook = Notebook::open(home.path());
            assert_eq!(notebook.read(), Notes::default());
            notebook.change(|n| n.told_that_it_stays = true);
            assert!(Notebook::open(home.path()).read().told_that_it_stays);
        }
    }

    #[test]
    fn reads_what_another_version_wrote() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("desktop.json");
        std::fs::write(&file, r#"{"told_that_it_stays":true,"later":[1,2]}"#).unwrap();
        assert!(Notebook::open(home.path()).read().told_that_it_stays);
    }

    #[test]
    fn writes_only_if_something_changed() {
        let home = tempfile::tempdir().unwrap();
        let notebook = Notebook::open(home.path());
        notebook.change(|n| n.told_that_it_stays = false);
        assert!(!home.path().join("desktop.json").exists());
    }

    #[test]
    fn goes_on_if_it_can_not_write() {
        let home = tempfile::tempdir().unwrap();
        // A folder is where the file should be.
        std::fs::create_dir(home.path().join("desktop.json")).unwrap();
        let notebook = Notebook::open(home.path());
        notebook.change(|n| n.told_that_it_stays = true);
        assert!(notebook.read().told_that_it_stays);
    }
}
