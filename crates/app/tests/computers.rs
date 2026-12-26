//! Letting computers in and shutting them out, also when something goes wrong in between.

mod common;

use std::fs;
use std::time::Duration;

use common::Computer;
use mytopus_app::Code;
use mytopus_core::store::lock;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A computer with a brain and a copy of it in this folder. Returns also its recovery key.
fn desk(storage: &TempDir) -> (Computer, Value, Value) {
    let place = Computer::place(storage);
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}));
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    (desk, place, kit["kit"]["key"].clone())
}

fn yes(check: &Value) -> Value {
    json!({"yes": true, "check": check})
}

fn no() -> Value {
    json!({"yes": false})
}

fn adding(desk: &Computer) -> Value {
    desk.ask("computers.add_status", json!({}))
}

fn joining(laptop: &Computer) -> Value {
    laptop.ask("setup.join_status", json!({}))["state"].clone()
}

/// The person says yes on both computers, and sees then that the numbers were not the same.
#[test]
fn a_no_after_the_yes_shuts_the_computer_out_again() {
    let withdrawn = json!({"state": "withdrawn", "name": "Laptop", "check": null});
    for (says_it_on_the_desk, is_ready, is_looking) in [
        (true, false, true),
        (true, true, true),
        (false, false, true),
        (false, false, false),
    ] {
        let storage = tempfile::tempdir().unwrap();
        let (desk, place, _) = desk(&storage);
        desk.save("fact", "Tea", "Two bags of tea.");
        let laptop = Computer::new();
        let check = desk.meet(&laptop, "Laptop", &place);
        laptop.ask("setup.join_answer", yes(&check));
        let done = json!({"state": "done", "name": "Laptop", "check": null});
        assert_eq!(desk.ask("computers.add_answer", yes(&check)), done);
        assert_eq!(desk.names(), ["Desk", "Laptop"]);
        if is_ready {
            assert_eq!(joining(&laptop), "ready");
        }

        if says_it_on_the_desk {
            assert_eq!(desk.ask("computers.add_answer", no()), withdrawn);
        } else {
            laptop.ask("setup.join_answer", no());
        }
        if is_looking {
            assert_eq!(adding(&desk), withdrawn);
            desk.app.work_once();
            // The person has seen it on the page.
            assert_eq!(desk.notices(), Vec::<String>::new());
        } else {
            desk.app.work_once();
            assert_eq!(desk.notices(), ["withdrawn:Laptop"]);
            desk.ask("notices.close", json!({"id": "withdrawn:Laptop"}));
            assert_eq!(desk.notices(), Vec::<String>::new());
        }
        assert_eq!(adding(&desk), withdrawn);
        assert_eq!(desk.names(), ["Desk"]);
        if is_ready {
            laptop.app.work_once();
            assert_eq!(laptop.state()["phase"], "removed");
        } else {
            assert_eq!(joining(&laptop), "refused");
            assert_eq!(laptop.state()["phase"], "new");
            assert_eq!(joining(&laptop), "refused");
        }
        // Nothing that is said later changes that, and the next try works.
        assert_eq!(desk.ask("computers.add_answer", yes(&check)), withdrawn);
        desk.let_in(&laptop, "Laptop", &place);
        assert_eq!(laptop.titles(), ["Tea"]);
    }
}

/// The yes fails, because the storage does not work at this moment. The question stays open.
#[test]
fn a_yes_can_be_repeated() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place, _) = desk(&storage);
    desk.save("fact", "Tea", "Two bags of tea.");
    desk.app.work_once();
    let laptop = Computer::new();
    let check = desk.meet(&laptop, "Laptop", &place);
    laptop.ask("setup.join_answer", yes(&check));
    let (packs, aside) = (storage.path().join("packs"), storage.path().join("aside"));
    fs::rename(&packs, &aside).unwrap();
    fs::write(&packs, "not a folder").unwrap();
    desk.fail("computers.add_answer", yes(&check));
    // Nobody has to hear of a computer that the person is adding right now.
    let is_about_it = |id: &String| id.starts_with("computer:");
    assert!(!desk.notices().iter().any(is_about_it));
    let asking = json!({"state": "asking", "name": null, "check": check});
    fs::remove_file(&packs).unwrap();
    fs::rename(&aside, &packs).unwrap();
    assert_eq!(adding(&desk), asking);
    let done = desk.ask("computers.add_answer", yes(&check));
    assert_eq!(done["state"], "done");
    assert_eq!(joining(&laptop), "ready");
    assert_eq!(laptop.titles(), ["Tea"]);
    assert_eq!(desk.names(), ["Desk", "Laptop"]);
    assert_eq!(desk.notices(), Vec::<String>::new());
}

/// The person starts again on the first computer. Whoever used the code before does not get in.
#[test]
fn a_new_code_ends_the_one_before() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place, _) = desk(&storage);
    let (stranger, laptop) = (Computer::new(), Computer::new());
    let check = desk.meet(&stranger, "Laptop", &place);
    stranger.ask("setup.join_answer", yes(&check));
    let code = desk.ask("computers.add_start", json!({}))["code"].clone();
    assert_eq!(adding(&desk)["state"], "waiting");
    let late = desk.fail("computers.add_answer", yes(&check));
    assert_eq!(late.code, Code::Changed);
    assert_eq!(joining(&stranger), "refused");

    let request = json!({"code": code, "place": place, "computer_name": "Laptop"});
    laptop.ask("setup.join_start", request);
    joining(&laptop);
    let check = adding(&desk)["check"].clone();
    assert_eq!(joining(&laptop), "asking");
    laptop.ask("setup.join_answer", yes(&check));
    assert_eq!(
        desk.ask("computers.add_answer", yes(&check))["state"],
        "done"
    );
    assert_eq!(joining(&laptop), "ready");
    assert_eq!(desk.names(), ["Desk", "Laptop"]);
}

/// The person goes away while the code is on the screen. Then it opens nothing any more, whether
/// somebody has typed it already or not.
#[test]
fn a_no_ends_a_code_that_nobody_has_used() {
    let refused = json!({"state": "refused", "name": null, "check": null});
    for (is_typed_before, is_looking) in [(false, false), (true, false), (true, true)] {
        let storage = tempfile::tempdir().unwrap();
        let (desk, place, _) = desk(&storage);
        let laptop = Computer::new();
        let code = desk.ask("computers.add_start", json!({}))["code"].clone();
        assert_eq!(adding(&desk)["state"], "waiting");
        let request = json!({"code": code, "place": place, "computer_name": "Laptop"});
        if is_typed_before {
            laptop.ask("setup.join_start", request.clone());
            assert_eq!(joining(&laptop), "waiting");
        }
        for _ in 0..2 {
            assert_eq!(desk.ask("computers.add_answer", no()), refused);
        }
        let messages = fs::read_dir(storage.path().join("pair")).unwrap();
        assert_eq!(messages.count(), 0);

        if !is_typed_before {
            laptop.ask("setup.join_start", request);
        }
        for _ in 0..2 {
            assert_eq!(joining(&laptop), "waiting");
            if is_looking {
                assert_eq!(adding(&desk), refused);
            }
            desk.app.work_once();
        }
        let late = json!({"yes": true, "check": "123 456"});
        assert_eq!(desk.ask("computers.add_answer", late), refused);
        assert_eq!(desk.names(), ["Desk"]);
        // The next try works on both of them.
        desk.let_in(&laptop, "Laptop", &place);
    }
}

/// One of the two programs ends before the person has said yes on both sides.
#[test]
fn a_program_that_ends_says_no() {
    let storage = tempfile::tempdir().unwrap();
    let (mut desk, place, _) = desk(&storage);
    let mut laptop = Computer::new();
    let check = desk.meet(&laptop, "Laptop", &place);
    laptop.ask("setup.join_answer", yes(&check));
    desk.restart();
    assert_eq!(joining(&laptop), "refused");

    let check = desk.meet(&laptop, "Laptop", &place);
    laptop.ask("setup.join_answer", yes(&check));
    laptop.restart();
    assert_eq!(adding(&desk)["state"], "refused");
    assert_eq!(desk.names(), ["Desk"]);

    // Once both have said yes, nothing is taken back.
    let check = desk.meet(&laptop, "Laptop", &place);
    laptop.ask("setup.join_answer", yes(&check));
    desk.ask("computers.add_answer", yes(&check));
    desk.restart();
    assert_eq!(joining(&laptop), "ready");
    laptop.restart();
    desk.app.work_once();
    laptop.app.work_once();
    assert_eq!(desk.names(), ["Desk", "Laptop"]);
    assert_eq!(laptop.names(), ["Laptop", "Desk"]);
    assert_eq!(desk.notices(), Vec::<String>::new());
}

/// Somebody has a copy of the desk. Nothing gets lost that either of the two does, but the person
/// has to hear of it, also if the two take turns. With the kit, the real one gets a new identity.
#[test]
fn both_copies_of_a_computer_go_on_until_the_person_ends_it() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place, key) = desk(&storage);
    let laptop = desk.invite("Laptop", &place);
    desk.app.work_once();
    let again = json!({"key": key, "place": place});
    assert_eq!(desk.fail("setup.recover_open", again).code, Code::Exists);

    let copy = desk.copied();
    copy.save("fact", "Bait", "From the copy.");
    copy.app.work_once();
    desk.app.work_once();
    assert_eq!(desk.notices(), ["twice:Desk"]);
    desk.ask("notices.close", json!({"id": "twice:Desk"}));
    desk.app.work_once();
    assert_eq!(desk.notices(), Vec::<String>::new());

    copy.save("fact", "More bait", "At the same time.");
    desk.save("fact", "Only here", "Nobody else has this yet.");
    let mini = desk.invite("Mini", &place);
    copy.app.work_once();
    for pc in [&desk, &laptop, &mini] {
        pc.app.work_once();
        assert_eq!(pc.titles(), ["Bait", "More bait", "Only here"]);
        assert_eq!(pc.notices().last().unwrap(), "twice:Desk");
    }

    assert_eq!(
        desk.recover("Desk", &key, &place, &["Desk"]),
        ["Desk", "Laptop", "Mini"]
    );
    desk.app.work_once();
    assert_eq!(desk.names(), ["Desk", "Laptop", "Mini"]);
    assert_eq!(desk.notices(), Vec::<String>::new());
    copy.app.work_once();
    assert_eq!(copy.state()["phase"], "removed");
    laptop.app.work_once();
    assert_eq!(laptop.titles(), ["Bait", "More bait", "Only here"]);
}

/// The kit was replaced on another computer, and this one has not heard of it yet.
#[test]
fn the_kit_is_tested_with_what_others_know() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, place, old) = desk(&storage);
    let laptop = desk.invite("Laptop", &place);
    let new = laptop.ask("recovery.new", json!({}))["kit"]["key"].clone();
    let text = new.as_str().unwrap();
    laptop.ask(
        "recovery.confirm",
        json!({"typed": &text[text.len() - 6..]}),
    );
    laptop.app.work_once();
    for (key, works) in [(&old, false), (&new, true)] {
        let answer = desk.ask("recovery.test", json!({"key": key}));
        assert_eq!(answer["works"], works, "{answer}");
    }
}

/// The settings can't be written for a moment. The person sees the error and presses the button
/// again.
#[test]
fn a_step_that_broke_off_can_be_repeated() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, _, _) = desk(&storage);
    let new = desk.ask("recovery.new", json!({}))["kit"]["key"].clone();
    let text = new.as_str().unwrap();
    let confirm = json!({"typed": &text[text.len() - 6..]});
    let pc = Computer::new();
    let create = json!({"computer_name": "PC"});
    let home = pc.dir.path().join("home");
    let before = || {
        let names = fs::read_dir(&home).unwrap().map(|e| e.unwrap().file_name());
        let mut names: Vec<String> = names.map(|n| n.to_string_lossy().into_owned()).collect();
        names.retain(|name| !name.ends_with(".lock"));
        names.sort();
        names
    };
    let config = |pc: &Computer| pc.dir.path().join("home/config.lock");
    let in_the_way = [&desk, &pc].map(|pc| lock(&config(pc), Duration::ZERO).unwrap());
    std::thread::scope(|scope| {
        scope.spawn(|| desk.fail("recovery.confirm", confirm.clone()));
        scope.spawn(|| pc.fail("setup.create", create.clone()));
    });
    drop(in_the_way);

    assert_eq!(pc.state()["phase"], "new");
    assert_eq!(before(), ["keychain", "secrets"]);
    assert_eq!(fs::read_dir(home.join("secrets")).unwrap().count(), 0);
    pc.ask("setup.create", create);
    assert_eq!(pc.state()["phase"], "ready");

    desk.ask("recovery.confirm", confirm);
    let test = desk.ask("recovery.test", json!({"key": new}));
    assert_eq!(
        (&test["works"], &test["copy"]),
        (&json!(true), &json!("works"))
    );
    assert_eq!(desk.notices(), Vec::<String>::new());
}
