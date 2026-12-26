//! A second look at adding a computer, as the screens see it. Each test says what should be true,
//! and shows a problem as long as it fails.

mod common;

use std::fs;
use std::thread;
use std::time::Duration;

use common::Computer;
use mytopus_app::Code;
use mytopus_core::store::lock;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A computer with a brain and a copy of it in this folder.
fn desk(storage: &TempDir) -> (Computer, Value) {
    let place = Computer::place(storage);
    let desk = Computer::ready("Desk");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    (desk, place)
}

/// Both computers show their number and ask the person. Returns the yes to it.
fn both_ask(desk: &Computer, laptop: &Computer, place: &Value) -> Value {
    let code = desk.ask("computers.add_start", json!({}));
    let request = json!({"code": code["code"], "place": place, "computer_name": "Laptop"});
    laptop.ask("setup.join_start", request);
    laptop.ask("setup.join_status", json!({}));
    let on_desk = desk.ask("computers.add_status", json!({}));
    let on_laptop = laptop.ask("setup.join_status", json!({}));
    let check = &on_desk["check"];
    assert_eq!(on_laptop, json!({"state": "asking", "check": check}));
    json!({"yes": true, "check": check})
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

/// The person says yes too early. The storage does not work at this moment, and whoever runs it
/// can see to that. Then the person looks once more and says no on one of the two computers. The
/// screen of the desk says "Nothing was shared".
fn say_no_after_a_yes_that_failed(on_the_desk: bool) {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place) = desk(&storage);
    desk.save("fact", "Tea", "Two bags of tea.");
    desk.app.work_once();
    let laptop = Computer::new();
    let yes = both_ask(&desk, &laptop, &place);

    let (packs, aside) = (storage.path().join("packs"), storage.path().join("aside"));
    fs::rename(&packs, &aside).unwrap();
    fs::write(&packs, "not a folder").unwrap();
    desk.fail("computers.add_answer", yes);
    fs::remove_file(&packs).unwrap();
    fs::rename(&aside, &packs).unwrap();

    let no = json!({"yes": false});
    match on_the_desk {
        true => desk.ask("computers.add_answer", no),
        false => laptop.ask("setup.join_answer", no),
    };
    let state = desk.ask("computers.add_status", json!({}));
    assert_eq!(state["state"], "refused");
    desk.app.work_once();
    let keys = fs::read_dir(storage.path().join("keys")).unwrap().count();
    assert_eq!(
        (names(&desk), keys),
        (vec!["Desk".to_owned()], 2),
        "computers that belong to the brain, and keys in the copy: one for the desk, one for the \
         kit. Notices about it: {}",
        desk.state()["notices"]
    );
}

#[test]
fn a_no_after_a_yes_that_failed_lets_nobody_in() {
    say_no_after_a_yes_that_failed(true);
}

#[test]
fn a_no_on_the_new_computer_after_a_yes_that_failed_lets_nobody_in() {
    say_no_after_a_yes_that_failed(false);
}

/// The yes takes a while, because the work in the background is using the storage. The person sees
/// their mistake and says no before anything was sent. The screen says at once "Nothing was shared".
#[test]
fn a_no_while_the_yes_is_on_its_way_counts_or_is_answered() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place) = desk(&storage);
    let laptop = Computer::new();
    let yes = both_ask(&desk, &laptop, &place);
    let work = lock(&desk.dir.path().join("home/sync.lock"), Duration::ZERO).unwrap();
    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(|| desk.app.call("computers.add_answer", yes));
        thread::sleep(Duration::from_millis(700));
        assert!(!first.is_finished(), "the yes should have to wait");
        let no = json!({"yes": false});
        let second = scope.spawn(|| desk.app.call("computers.add_answer", no));
        thread::sleep(Duration::from_millis(300));
        drop(work);
        (first.join().unwrap(), second.join().unwrap())
    });
    let is_in = names(&desk) != ["Desk"];
    let is_told = second.as_ref().is_err_and(|e| e.code != Code::Changed);
    assert!(
        !is_in || is_told,
        "the computer was let in ({first:?}), and this is the answer to the no: {second:?}"
    );
}

/// The other computer does not ask any more, so the person presses "Stop" on the new one, as the
/// page says. At this moment the new one is just moving in. The screen says at once "This computer
/// was not added", whatever the program answers.
#[test]
fn a_stop_during_the_last_step_counts_or_is_answered() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place) = desk(&storage);
    let laptop = Computer::new();
    let yes = both_ask(&desk, &laptop, &place);
    laptop.ask("setup.join_answer", yes.clone());
    desk.ask("computers.add_answer", yes);

    let home = laptop.dir.path().join("home");
    // The last step takes a while, here because another program changes the settings.
    let settings = lock(&home.join("config.lock"), Duration::ZERO).unwrap();
    let answer = thread::scope(|scope| {
        let last = scope.spawn(|| laptop.ask("setup.join_status", json!({})));
        while !home.join("device.json").exists() {
            assert!(!last.is_finished(), "the last step should have to wait");
            thread::sleep(Duration::from_millis(10));
        }
        let stop = json!({"yes": false});
        let no = scope.spawn(|| laptop.app.call("setup.join_answer", stop));
        thread::sleep(Duration::from_millis(500));
        drop(settings);
        last.join().unwrap();
        no.join().unwrap()
    });
    let is_new = laptop.state()["phase"] == "new";
    let is_told = answer.as_ref().is_err_and(|e| e.code != Code::NotReady);
    assert!(
        is_new || is_told,
        "the computer belongs to the brain, and this is the answer to the no: {answer:?}"
    );
}

/// The last step fails, and the hint of the program says "Then try again".
#[cfg(windows)]
#[test]
fn the_last_step_can_be_tried_again() {
    use std::os::windows::fs::OpenOptionsExt;

    let storage = tempfile::tempdir().unwrap();
    let (desk, place) = desk(&storage);
    let laptop = desk.invite("Laptop", &place);
    let id = laptop.state()["computer"]["id"].clone();
    desk.ask("computers.remove", json!({"id": id}));
    desk.app.work_once();
    laptop.app.work_once();
    assert_eq!(laptop.state()["phase"], "removed");

    // The person has found it again. An agent there still reads something in the old brain.
    let yes = both_ask(&desk, &laptop, &place);
    laptop.ask("setup.join_answer", yes.clone());
    desk.ask("computers.add_answer", yes);
    let old = laptop.dir.path().join("home/vault/remote.json");
    let only_reading = 1;
    let agent = fs::OpenOptions::new()
        .read(true)
        .share_mode(only_reading)
        .open(old)
        .unwrap();
    let problem = laptop.fail("setup.join_status", json!({}));
    assert!(
        problem
            .hint
            .as_ref()
            .is_some_and(|hint| hint.contains("Then try again")),
        "{problem:?}"
    );
    drop(agent);
    let state = laptop.ask("setup.join_status", json!({}));
    assert_eq!(state, json!({"state": "ready", "check": null}));
}

/// A computer that was lost turns up again, and the person adds it once more, as the pages say. Its
/// folder with the readable files is still the one from before.
#[test]
fn a_computer_that_comes_back_does_not_bring_back_what_was_erased() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place) = desk(&storage);
    desk.save("fact", "Tea", "Two bags of tea.");
    let deleted = desk.save("fact", "Old address", "The old address is Elm Street 5.");
    let erased = desk.save("fact", "Illness", "Nobody may ever read this again.");
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);
    laptop.app.work_once();
    let id = laptop.state()["computer"]["id"].clone();

    desk.ask("computers.remove", json!({"id": id}));
    desk.ask("items.delete", json!({"ids": [deleted]}));
    desk.ask("items.erase", json!({"id": erased}));
    desk.app.work_once();
    laptop.app.work_once();
    assert_eq!(laptop.state()["phase"], "removed");
    assert_eq!(desk.titles(), ["Tea"]);

    desk.let_in(&laptop, "Laptop", &place);
    for _ in 0..2 {
        laptop.app.work_once();
        desk.app.work_once();
    }
    assert_eq!(desk.titles(), ["Tea"]);
}
