//! Hostile things in the brain folder. Found by a security review.

use std::fs;
use std::path::PathBuf;

use mytopus_core::folder;
use mytopus_core::items::{Draft, Who};
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Kind, SignedGenesis};
use mytopus_core::spaces::PERSONAL;
use mytopus_core::store::Store;
use tempfile::TempDir;

struct Brain {
    store: Store,
    /// The readable folder.
    dir: PathBuf,
    /// Holds the brain, the folder and what is next to them.
    _temp: TempDir,
}

fn brain() -> Brain {
    let temp = tempfile::tempdir().unwrap();
    let key = SecretKey::generate();
    let recovery = SecretKey::generate();
    let genesis = SignedGenesis::new(&key, "PC", &recovery, VaultKey::generate().id(), 1);
    Brain {
        store: Store::create(&temp.path().join("home"), key, &genesis).unwrap(),
        dir: temp.path().join("Mytopus"),
        _temp: temp,
    }
}

impl Brain {
    fn add(&mut self, kind: Kind, name: &str, text: &str) {
        let draft = Draft::new(kind, PERSONAL, name, text);
        self.store.save(&Who::Person, draft).unwrap();
    }

    /// A brain with one rule, whose file somebody replaced by a folder with the same name. The
    /// next sync wants to put the rule back, which can't work.
    fn block_a_rule(&mut self) {
        self.add(Kind::Instruction, "Commits", "Short messages.");
        folder::sync(&mut self.store, &self.dir).unwrap();
        let rule = self.dir.join("personal/instructions/commits.md");
        fs::remove_file(&rule).unwrap();
        fs::create_dir(&rule).unwrap();
    }
}

#[test]
fn one_path_that_can_not_be_written_does_not_stop_the_whole_folder() {
    let mut brain = brain();
    brain.block_a_rule();
    // Everything after it in the alphabet has to arrive all the same.
    brain.add(Kind::Task, "Paint the wall", "Blue.");
    let result = folder::sync(&mut brain.store, &brain.dir);
    let task = brain.dir.join("personal/tasks/paint-the-wall.md");
    assert!(task.is_file(), "{result:?}");
}

/// While the folder can't be brought up to date, a new file must not be taken in again each time.
/// The background work does this every few seconds.
#[test]
fn a_new_file_is_taken_in_only_once() {
    let mut brain = brain();
    brain.block_a_rule();
    let tasks = brain.dir.join("personal/tasks");
    fs::create_dir_all(&tasks).unwrap();
    fs::write(tasks.join("buy-milk.md"), "# Buy milk\n\nTwo litres.\n").unwrap();
    for _ in 0..3 {
        let _ = folder::sync(&mut brain.store, &brain.dir);
    }
    let views = brain.store.views(&Who::Person);
    assert_eq!(views.iter().filter(|v| v.kind == Kind::Task).count(), 1);
}

/// A skill with the files `notes` and `notes/today.md` can't exist on any disk.
#[test]
fn a_skill_that_can_not_be_written_is_refused() {
    let mut brain = brain();
    let mut skill = Draft::new(Kind::Skill, PERSONAL, "tidy", "# Tidy\n\nSort the imports.");
    for path in ["notes", "notes/today.md"] {
        skill.files.insert(path.into(), Some(b"x".to_vec()));
    }
    if brain.store.save(&Who::Person, skill).is_err() {
        return;
    }
    let result = folder::sync(&mut brain.store, &brain.dir);
    assert!(result.is_ok(), "saved, and now: {:?}", result.err());
}

/// On Windows and on most Macs, `Facts` and `facts` are the same folder, so a link with the name
/// `Facts` is one, too.
#[cfg(windows)]
#[test]
fn a_link_with_other_capitals_is_a_link() {
    let mut brain = brain();
    let outside = brain.dir.with_file_name("outside");
    fs::create_dir(&outside).unwrap();
    fs::create_dir_all(brain.dir.join("personal")).unwrap();
    let done = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([&brain.dir.join("personal\\Facts"), &outside])
        .output()
        .unwrap();
    assert!(done.status.success());

    brain.add(Kind::Fact, "Tea", "Green.");
    let result = folder::sync(&mut brain.store, &brain.dir);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    let report = result.expect("one link does not stop the whole folder");
    assert!(report.problems.iter().any(|p| p.message.contains("link")));
}
