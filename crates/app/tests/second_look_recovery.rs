//! A second look at getting the brain back with the recovery kit, as the screens see it. Each test
//! says what should be true, and shows a problem as long as it fails.

mod common;

use std::collections::BTreeSet;
use std::time::Duration;

use common::Computer;
use mytopus_app::Code;
use mytopus_core::store::lock;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Two computers that share a brain, and its recovery key.
fn two_computers(storage: &TempDir) -> (Computer, Computer, Value) {
    let place = Computer::place(storage);
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}));
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let tablet = desk.invite("Tablet", &place);
    desk.app.work_once();
    (desk, tablet, kit["kit"]["key"].clone())
}

/// The names of the computers that belong to the brain.
fn names(computer: &Computer) -> Vec<String> {
    let list = computer.ask("computers.list", json!({}));
    let list = list["computers"].as_array().unwrap().iter();
    let present = list.filter(|c| c["removed"] == json!(false));
    present
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The person says that both computers are gone, but the network fails on the way. The page with
/// the question is still there. Now the person finds the tablet and changes the answer.
#[test]
fn a_second_try_counts_with_its_own_answers() {
    let storage = tempfile::tempdir().unwrap();
    let (_desk, _tablet, key) = two_computers(&storage);
    let new = Computer::new();
    let open = json!({"key": key, "place": Computer::place(&storage)});
    let answer = new.ask("setup.recover_open", open);
    let computers = answer["computers"].as_array().unwrap();
    let [desk, tablet] = ["Desk", "Tablet"].map(|name| {
        let found = computers.iter().find(|c| c["name"] == name).unwrap();
        &found["id"]
    });

    let room = new.dir.path().join("home/setting-up");
    let in_the_way = lock(&room.join("sync.lock"), Duration::ZERO).unwrap();
    let both = json!({"computer_name": "New", "remove": [desk, tablet]});
    new.fail("setup.recover", both);
    drop(in_the_way);
    let only_desk = json!({"computer_name": "New", "remove": [desk]});
    new.ask("setup.recover", only_desk);
    assert_eq!(names(&new), ["New", "Tablet"]);
}

/// The tablet can't open its brain any more, so the person gets it back with the kit on the same
/// computer. Its folder with the readable files is still the one from before. In the meantime they
/// have erased something for good on the other computer.
#[test]
fn a_recovery_does_not_bring_back_what_was_erased() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, tablet, key) = two_computers(&storage);
    desk.save("fact", "Tea", "Two bags of tea.");
    let erased = desk.save("fact", "Illness", "Nobody may ever read this again.");
    desk.app.work_once();
    tablet.app.work_once();
    assert_eq!(tablet.titles(), ["Illness", "Tea"]);
    desk.ask("items.erase", json!({"id": erased}));
    desk.app.work_once();
    assert_eq!(desk.titles(), ["Tea"]);

    std::fs::remove_file(tablet.dir.path().join("home/device.json")).unwrap();
    assert_eq!(tablet.state()["phase"], "locked");
    tablet.recover("Tablet", &key, &Computer::place(&storage), &["Tablet"]);
    for _ in 0..2 {
        tablet.app.work_once();
        desk.app.work_once();
    }
    assert_eq!(desk.titles(), ["Tea"]);
}

/// The program of a cloud drive is still copying, or somebody has damaged a file. The person hears
/// of it before they say which computers are gone, although nobody knows from whom that file is.
#[test]
fn a_recovery_says_when_something_is_missing() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, _tablet, key) = two_computers(&storage);
    let packs = || {
        let files = std::fs::read_dir(storage.path().join("packs")).unwrap();
        files
            .map(|file| file.unwrap().path())
            .collect::<BTreeSet<_>>()
    };
    let before = packs();
    desk.save("fact", "Tea", "Two bags of tea.");
    desk.app.work_once();
    let late = packs().difference(&before).next().unwrap().clone();
    let whole = std::fs::read(&late).unwrap();

    let new = Computer::new();
    let open = json!({"key": key, "place": Computer::place(&storage)});
    let finish = json!({"computer_name": "New", "remove": []});
    let missing = || {
        let answer = new.ask("setup.recover_open", open.clone());
        assert_eq!(answer["missing"], json!([]));
        answer["incomplete"].clone()
    };
    for part in [&whole[..0], &whole[..whole.len() / 2], b"something else"] {
        std::fs::write(&late, part).unwrap();
        assert_eq!(missing(), true);
        std::fs::write(&late, &whole).unwrap();
        assert_eq!(missing(), false);
    }

    // It goes away again while the person thinks. They have to hear of that as well.
    std::fs::write(&late, &whole[..20]).unwrap();
    let changed = new.fail("setup.recover", finish.clone());
    assert_eq!(changed.code, Code::Changed);
    std::fs::write(&late, &whole).unwrap();
    assert_eq!(missing(), false);
    new.ask("setup.recover", finish);
    assert_eq!(new.titles(), ["Tea"]);
}

/// The key of the kit is only in memory. It is in no file and in no answer, also after a mistake.
#[test]
fn the_key_of_the_kit_stays_nowhere() {
    let storage = tempfile::tempdir().unwrap();
    let (_desk, _tablet, key) = two_computers(&storage);
    let place = Computer::place(&storage);
    let key = key.as_str().unwrap();
    let secret = &key[key.len() - 40..key.len() - 2];
    let new = Computer::new();
    let check = |when: &str, said: String| {
        assert!(!said.contains(secret), "{when}: {said}");
        let places = [new.dir.path(), storage.path()];
        let files = places.into_iter().flat_map(walkdir::WalkDir::new);
        let files = files.map(Result::unwrap);
        for file in files.filter(|file| file.file_type().is_file()) {
            let name = file.path().display().to_string();
            let Ok(data) = std::fs::read(file.path()) else {
                assert!(name.ends_with(".lock"), "{when}: {name} can't be read");
                continue;
            };
            let text = String::from_utf8_lossy(&data).to_uppercase();
            assert!(!text.contains(secret), "{when}: {name}");
        }
    };

    let open = |key: &str, place: &Value| json!({"key": key, "place": place});
    let fail = |request: Value| format!("{:?}", new.fail("setup.recover_open", request));
    let last = if key.ends_with('Q') { 'P' } else { 'Q' };
    let typo = format!("{}{last}", &key[..key.len() - 1]);
    check("a typing mistake", fail(open(&typo, &place)));
    let empty = tempfile::tempdir().unwrap();
    let elsewhere = Computer::place(&empty);
    check("the wrong place", fail(open(key, &elsewhere)));
    let mut odd = open(key, &place);
    odd["more"] = json!(1);
    check("a request with a mistake", fail(odd));

    let answer = new.ask("setup.recover_open", open(key, &place));
    check("the question", answer.to_string());
    let finish = json!({"computer_name": "New", "remove": []});
    check("the end", new.ask("setup.recover", finish).to_string());
    new.app.work_once();
    check("later", new.state().to_string());
}

/// The brain is in its place, and then the settings can't be written, for example because the disk
/// is full for a moment. The documents say that everything can be repeated.
#[test]
fn the_recovery_can_be_repeated_when_the_settings_were_not_written() {
    let storage = tempfile::tempdir().unwrap();
    let (_desk, _tablet, key) = two_computers(&storage);
    let new = Computer::new();
    let open = json!({"key": key, "place": Computer::place(&storage)});
    new.ask("setup.recover_open", open.clone());
    let settings = new.dir.path().join("home/config.lock");
    let in_the_way = lock(&settings, Duration::ZERO).unwrap();
    let finish = json!({"computer_name": "New", "remove": []});
    new.fail("setup.recover", finish.clone());
    drop(in_the_way);

    // What a person can do now: the same once more, or everything from the start.
    let again = new.app.call("setup.recover", finish);
    let from_the_start = new.app.call("setup.recover_open", open);
    let state = new.state();
    assert!(
        again.is_ok() || from_the_start.is_ok() || state["copy"]["on"] == true,
        "the phase is {}, but the copy is off. Once more: {again:?}. From the start: \
         {from_the_start:?}",
        state["phase"]
    );
}
