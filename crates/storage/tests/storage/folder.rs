//! A folder as the place of the copy.

use std::fs;
use std::path::Path;

use mytopus_core::remote::{Remote, RemoteError};
use mytopus_storage::{Place, open};

use crate::contract::{self, Race, file};

fn open_folder(path: &Path) -> Box<dyn Remote> {
    let place = Place::Folder { path: path.into() };
    open(&place, None, Path::new("not used")).unwrap()
}

#[test]
fn follows_the_contract() {
    let dir = tempfile::tempdir().unwrap();
    contract::run(&|| open_folder(dir.path()), Race::TwoComputers);
}

#[test]
fn an_interrupted_upload_is_never_seen() {
    let dir = tempfile::tempdir().unwrap();
    let remote = open_folder(dir.path());
    remote.put_new("packs/1.age", b"whole").unwrap();
    // What a computer leaves behind that stops in the middle, and files of other programs.
    for name in [
        ".mytopus-0123456789abcdef0123456789abcdef.tmp",
        "2 (conflicted copy).age",
        "Thumbs.db",
        "desktop.ini",
        ".DS_Store",
    ] {
        fs::write(dir.path().join("packs").join(name), b"half").unwrap();
    }
    let expected = [file("desktop.ini", 4), file("packs/1.age", 5)];
    fs::rename(
        dir.path().join("packs/desktop.ini"),
        dir.path().join("desktop.ini"),
    )
    .unwrap();
    assert_eq!(contract::list(&*remote, ""), expected);
    remote.put_new("packs/2.age", b"again").unwrap();
    assert_eq!(remote.get("packs/2.age", 5).unwrap(), b"again");
}

#[test]
fn a_drive_can_go_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let drive = dir.path().join("drive");
    let elsewhere = dir.path().join("in a pocket");
    fs::create_dir(&drive).unwrap();
    let remote = open_folder(&drive);
    remote.put_new("packs/1.age", b"x").unwrap();

    fs::rename(&drive, &elsewhere).unwrap();
    let error = remote.put_new("packs/2.age", b"x").unwrap_err();
    assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
    assert!(matches!(
        mytopus_storage::check(&*remote),
        Err(RemoteError::Unreachable(_))
    ));
    assert!(!drive.exists(), "nothing may be made in place of the drive");

    fs::rename(&elsewhere, &drive).unwrap();
    assert_eq!(contract::list(&*remote, ""), [file("packs/1.age", 1)]);
    remote.put_new("packs/2.age", b"x").unwrap();
}
