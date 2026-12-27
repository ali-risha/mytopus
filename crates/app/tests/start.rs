//! From the first start to several computers that share a brain.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::Computer;
use mytopus_app::Code;
use mytopus_core::store::lock;
use serde_json::{Value, json};

fn last_letters(kit: &Value) -> String {
    let key = kit["key"].as_str().unwrap();
    key[key.len() - 6..].to_lowercase()
}

#[test]
fn the_first_start() {
    let pc = Computer::new();
    let state = pc.state();
    assert_eq!(state["phase"], "new");
    assert_eq!(
        (&state["computer"], &state["waiting"]),
        (&Value::Null, &json!(0))
    );
    let revision = state["revision"].clone();
    assert_eq!(pc.state()["revision"], revision);
    for method in [
        "items.list",
        "waiting.list",
        "computers.list",
        "copy.now",
        "recovery.new",
    ] {
        assert_eq!(pc.fail(method, json!({})).code, Code::NotReady, "{method}");
    }
    pc.ask("settings.set", json!({"theme": "dark"}));

    let look = pc.ask("setup.look", json!({}));
    assert!(!look["computer_name"].as_str().unwrap().is_empty());
    assert_eq!(look["keychain"], "file");
    let agents = json!([{
        "id": "testy", "name": "Testy", "installed": true, "can_be_unasked": false, "options": null,
    }]);
    assert_eq!(look["agents"], agents);
    let no_name = pc.fail("setup.create", json!({"computer_name": " "}));
    assert_eq!(no_name.code, Code::Invalid);

    let answer = pc.ask("setup.create", json!({"computer_name": "Desk"}));
    let kit = &answer["kit"];
    let state = pc.state();
    assert_eq!(
        (&state["phase"], &state["kit_saved"]),
        (&json!("ready"), &json!(false))
    );
    assert_eq!(state["computer"]["name"], "Desk");
    assert_ne!(state["revision"], revision);
    assert_eq!(pc.ask("settings.get", json!({}))["theme"], "dark");
    // A second start must never replace a brain.
    let again = pc.fail("setup.create", json!({"computer_name": "Desk"}));
    assert_eq!(again.code, Code::Exists);

    let wrong = pc.fail("recovery.confirm", json!({"typed": "aaaaaa"}));
    assert_eq!(wrong.code, Code::Wrong);
    pc.ask("recovery.confirm", json!({"typed": last_letters(kit)}));
    assert_eq!(pc.state()["kit_saved"], true);
    let test = |key: &Value| pc.ask("recovery.test", json!({"key": key}))["works"].clone();
    assert_eq!(test(&kit["key"]), true);
    assert_eq!(test(&kit["file_text"]), true);

    // The key is nowhere on the computer.
    let key = kit["key"].as_str().unwrap().as_bytes();
    for file in walkdir::WalkDir::new(pc.dir.path()) {
        let file = file.unwrap();
        if file.file_type().is_file() {
            let data = fs::read(file.path()).unwrap();
            assert!(!data.windows(key.len()).any(|w| w == key), "{file:?}");
        }
    }
}

#[test]
fn a_new_kit_replaces_the_old_one_once_it_is_confirmed() {
    let pc = Computer::new();
    let old = pc.ask("setup.create", json!({"computer_name": "Desk"}))["kit"].clone();
    pc.ask("recovery.confirm", json!({"typed": last_letters(&old)}));
    let none = pc.fail("recovery.confirm", json!({"typed": last_letters(&old)}));
    assert_eq!(none.code, Code::NotReady);

    let new = pc.ask("recovery.new", json!({}))["kit"].clone();
    let works = |kit: &Value| pc.ask("recovery.test", json!({"key": kit["key"]}))["works"].clone();
    assert_eq!((works(&old), works(&new)), (json!(true), json!(false)));
    let wrong = pc.fail("recovery.confirm", json!({"typed": last_letters(&old)}));
    assert_eq!(wrong.code, Code::Wrong);
    pc.ask("recovery.confirm", json!({"typed": last_letters(&new)}));
    assert_eq!((works(&old), works(&new)), (json!(false), json!(true)));
}

#[test]
fn several_computers_share_a_brain() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}))["kit"].clone();
    desk.save("fact", "Coffee", "No sugar in the coffee.");
    let no_copy = desk.fail("computers.add_start", json!({}));
    assert_eq!(no_copy.code, Code::NoCopy);

    let check = |pc: &Computer| pc.ask("copy.check", json!({"place": place}));
    let empty = json!({"ok": true, "has_brain": false, "same_brain": false, "server_keys": [], "problem": null});
    assert_eq!(check(&desk), empty);
    desk.ask("copy.set", json!({"place": place}));
    let copy = desk.state()["copy"].clone();
    assert_eq!((&copy["on"], &copy["busy"]), (&json!(true), &json!(true)));
    desk.app.work_once();
    let copy = desk.state()["copy"].clone();
    assert_eq!(
        (&copy["busy"], &copy["problem"]),
        (&json!(false), &Value::Null)
    );
    assert!(copy["last"].is_i64());
    let ours = json!({"ok": true, "has_brain": true, "same_brain": true, "server_keys": [], "problem": null});
    assert_eq!(check(&desk), ours);

    let laptop = desk.invite("Laptop", &place);
    let state = laptop.state();
    assert_eq!(
        (&state["phase"], &state["kit_saved"]),
        (&json!("ready"), &json!(true))
    );
    assert_eq!(laptop.titles(), ["Coffee"]);
    let id = laptop.save("fact", "Tea", "Milk in the tea.");
    laptop.app.work_once();
    desk.app.work_once();
    assert_eq!(desk.titles(), ["Coffee", "Tea"]);
    let tea = desk.ask("items.get", json!({"id": id}));
    let by = json!({"who": "person", "agent": null, "agent_name": null, "session": null,
        "computer": "Laptop"});
    assert_eq!(tea["item"]["by"], by);
    let list = desk.ask("computers.list", json!({}))["computers"].clone();
    let names: Vec<&Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["name"])
        .collect();
    assert_eq!(names, ["Desk", "Laptop"]);
    assert_eq!(
        (&list[0]["this"], &list[1]["this"]),
        (&json!(true), &json!(false))
    );

    // Both computers are lost.
    let new = Computer::new();
    let other_kit = Computer::new().ask("setup.create", json!({"computer_name": "X"}));
    let open = json!({"key": other_kit["kit"]["key"], "place": place});
    let wrong = new.fail("setup.recover_open", open);
    assert_eq!(wrong.code, Code::Wrong);
    assert_eq!(new.state()["phase"], "new");
    let asked = new.recover("New", &kit["key"], &place, &["Desk", "Laptop"]);
    assert_eq!(asked, ["Desk", "Laptop"]);
    assert_eq!(new.titles(), ["Coffee", "Tea"]);
    assert_eq!(new.state()["copy"]["on"], true);
    assert_eq!(new.state()["notices"], json!([]));
    for lost in [&desk, &laptop] {
        lost.app.work_once();
        assert_eq!(lost.state()["phase"], "removed");
    }
}

/// Between the two steps the person has time to think, and anything can happen.
#[test]
fn a_recovery_waits_for_the_person() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}))["kit"].clone();
    desk.save("fact", "Coffee", "No sugar in the coffee.");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);
    laptop.app.work_once();
    let files = || walkdir::WalkDir::new(storage.path()).into_iter().count();
    let before = files();

    let mut new = Computer::new();
    let finish = |remove: &[&Value]| json!({"computer_name": "New", "remove": remove});
    assert_eq!(
        new.fail("setup.recover", finish(&[])).code,
        Code::NotReady,
        "nothing is open yet"
    );
    let open = json!({"key": kit["key"], "place": place});
    let answer = new.ask("setup.recover_open", open.clone());
    let shown = answer["computers"].as_array().unwrap().iter();
    let shown: Vec<_> = shown
        .map(|c| (c["name"].as_str().unwrap(), c["last_seen"].is_i64()))
        .collect();
    // The laptop has never saved anything.
    assert_eq!(shown, [("Desk", true), ("Laptop", false)]);
    assert_eq!(answer["missing"], json!([]));
    assert_eq!((&new.state()["phase"], files()), (&json!("new"), before));

    // The person closes the window. Nothing of the brain stays on this computer.
    let home = new.dir.path().join("home");
    let secrets = || fs::read_dir(home.join("secrets")).map_or(0, Iterator::count);
    assert!(home.join("setting-up/vault").is_dir());
    assert_eq!(secrets(), 1);
    new.app.stop();
    assert!(!home.join("setting-up").exists());
    assert_eq!(secrets(), 0);
    assert_eq!(new.fail("setup.recover", finish(&[])).code, Code::NotReady);

    // Or the program ends in the middle, and starts again later.
    new.ask("setup.recover_open", open.clone());
    let kept = new.dir.path().join("kept");
    fs::rename(home.join("setting-up"), &kept).unwrap();
    let key = fs::read_dir(home.join("secrets")).unwrap().next().unwrap();
    let key = key.unwrap().path();
    let text = fs::read(&key).unwrap();
    new.restart();
    fs::rename(&kept, home.join("setting-up")).unwrap();
    fs::write(&key, text).unwrap();
    new.app.start_working();
    let start = std::time::Instant::now();
    while home.join("setting-up").exists() || secrets() > 0 {
        assert!(start.elapsed().as_secs() < 60, "it is still there");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // Somebody else takes the lead in the same program.
    new.ask("setup.recover_open", open.clone());
    new.ask("setup.create", json!({"computer_name": "Other"}));
    assert_eq!(new.fail("setup.recover", finish(&[])).code, Code::NotReady);

    // Somebody adds a computer while the person thinks. The person has to hear of it first.
    let new = Computer::new();
    let answer = new.ask("setup.recover_open", open.clone());
    let phone = desk.invite("Phone", &place);
    let id = |answer: &Value, n: usize| answer["computers"][n]["id"].clone();
    let early = new.fail("setup.recover", finish(&[&id(&answer, 1)]));
    assert_eq!(early.code, Code::Changed);
    assert_eq!(new.fail("setup.recover", finish(&[])).code, Code::NotReady);
    assert_eq!(names(&desk), ["Desk", "Laptop", "Phone"]);

    // With the stolen laptop, this does not help.
    let answer = new.ask("setup.recover_open", open);
    assert_eq!(answer["computers"].as_array().unwrap().len(), 3);
    let laptop_id = id(&answer, 1);
    let tablet = laptop.invite("Tablet", &place);
    let stranger = json!("0".repeat(64));
    for wrong in [&json!("nonsense"), &stranger] {
        let refused = new.fail("setup.recover", finish(&[&laptop_id, wrong]));
        assert_eq!(refused.code, Code::NotFound);
    }
    new.ask("setup.recover", finish(&[&laptop_id]));
    assert_eq!(names(&new), ["New", "Desk", "Phone"]);
    assert_eq!(notices(&new), Vec::<String>::new());
    for thief in [&laptop, &tablet] {
        thief.app.work_once();
        assert_eq!(thief.state()["phase"], "removed");
    }
    for own in [&desk, &phone] {
        own.app.work_once();
        assert_eq!(own.state()["phase"], "ready");
        let mut names = names(own);
        names.sort();
        assert_eq!(names, ["Desk", "New", "Phone"]);
    }
}

/// The names of the computers that belong to the brain.
fn names(pc: &Computer) -> Vec<String> {
    let list = pc.ask("computers.list", json!({}));
    let list = list["computers"].as_array().unwrap().iter();
    let present = list.filter(|c| c["removed"] == json!(false));
    present
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_kit_is_tested_with_the_copy() {
    let storage = tempfile::tempdir().unwrap();
    let folder = storage.path().join("drive");
    fs::create_dir(&folder).unwrap();
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}))["kit"].clone();
    let test = |key: &Value| {
        let answer = desk.ask("recovery.test", json!({"key": key}));
        let problem = answer["problem"]["code"].as_str().map(str::to_owned);
        let copy = answer["copy"].as_str().unwrap().to_owned();
        (answer["works"] == json!(true), copy, problem)
    };
    let is = |works: bool, copy: &str, problem: Option<&str>| {
        (works, copy.to_owned(), problem.map(str::to_owned))
    };
    assert_eq!(test(&kit["key"]), is(true, "off", None));
    desk.ask(
        "copy.set",
        json!({"place": {"type": "folder", "path": folder}}),
    );
    desk.app.work_once();
    assert_eq!(test(&kit["key"]), is(true, "works", None));
    let other = Computer::new().ask("setup.create", json!({"computer_name": "X"}));
    assert_eq!(test(&other["kit"]["key"]), is(false, "off", None));

    // The copy hears of a new kit at once.
    let new = desk.ask("recovery.new", json!({}))["kit"].clone();
    desk.ask("recovery.confirm", json!({"typed": last_letters(&new)}));
    assert_eq!(test(&kit["key"]), is(false, "off", None));
    assert_eq!(test(&new["key"]), is(true, "works", None));
    // Another program is using the storage for a long time. Then nothing changes.
    let last = desk.ask("recovery.new", json!({}))["kit"].clone();
    let confirm = json!({"typed": last_letters(&last)});
    let busy = lock(&desk.dir.path().join("home/sync.lock"), Duration::ZERO).unwrap();
    std::thread::scope(|scope| {
        let refused = scope.spawn(|| desk.fail("recovery.confirm", confirm.clone()));
        let result = scope.spawn(|| test(&new["key"])).join().unwrap();
        assert_eq!(result, is(true, "failed", Some("busy")));
        assert_eq!(refused.join().unwrap().code, Code::Busy);
    });
    drop(busy);
    assert_eq!(test(&new["key"]), is(true, "works", None));
    desk.ask("recovery.confirm", confirm);
    assert_eq!(test(&new["key"]), is(false, "off", None));
    assert_eq!(test(&last["key"]), is(true, "works", None));
    let new = last;

    fs::rename(&folder, storage.path().join("aside")).unwrap();
    assert_eq!(test(&new["key"]), is(true, "failed", Some("offline")));
}

#[test]
fn a_lost_computer_is_shut_out_and_can_come_back() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::ready("Desk");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);
    laptop.ask("settings.set", json!({"theme": "light"}));
    let id = laptop.state()["computer"]["id"].clone();
    let own = desk.state()["computer"]["id"].clone();
    assert_eq!(
        desk.fail("computers.remove", json!({"id": own})).code,
        Code::NotAllowed
    );
    desk.ask("computers.remove", json!({"id": id}));
    desk.ask("computers.remove", json!({"id": id}));
    desk.save("fact", "Secret plan", "Nothing for the laptop.");
    desk.app.work_once();
    let list = desk.ask("computers.list", json!({}))["computers"].clone();
    assert_eq!(
        (&list[1]["name"], &list[1]["removed"]),
        (&json!("Laptop"), &json!(true))
    );

    laptop.app.work_once();
    let state = laptop.state();
    assert_eq!(state["phase"], "removed", "{state}");
    assert_eq!(state["notices"].as_array().unwrap().len(), 1);
    assert_eq!(laptop.fail("items.list", json!({})).code, Code::NotAllowed);
    laptop.app.work_once();

    // The person found it again.
    desk.let_in(&laptop, "Laptop again", &place);
    assert_eq!(laptop.state()["phase"], "ready");
    assert_eq!(laptop.titles(), ["Secret plan"]);
    assert_eq!(laptop.ask("settings.get", json!({}))["theme"], "light");
}

#[test]
fn a_computer_that_nobody_wants_does_not_get_in() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::ready("Desk");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let stranger = Computer::new();
    let code = desk.ask("computers.add_start", json!({}))["code"].clone();
    let join = |code: &str| json!({"code": code, "place": place, "computer_name": "Stranger"});
    let short = stranger.fail("setup.join_start", join("ABCDE-FGHJK"));
    assert_eq!(short.code, Code::Wrong);
    stranger.ask("setup.join_start", join(code.as_str().unwrap()));
    stranger.ask("setup.join_status", json!({}));
    assert_eq!(
        desk.ask("computers.add_status", json!({}))["state"],
        "asking"
    );
    let refused = json!({"state": "refused", "name": null, "check": null});
    let answer = |yes: bool| desk.ask("computers.add_answer", json!({"yes": yes}));
    assert_eq!(answer(false), refused);
    assert_eq!(desk.ask("computers.add_status", json!({})), refused);
    // Nothing that is said later makes a yes out of it.
    assert_eq!(answer(true), refused);
    assert_eq!(
        stranger.ask("setup.join_status", json!({})),
        json!({"state": "refused", "check": null})
    );
    assert_eq!(stranger.state()["phase"], "new");
    assert_eq!(
        desk.ask("computers.list", json!({}))["computers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn both_computers_have_to_show_the_same_number() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::ready("Desk");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let laptop = Computer::new();
    let nobody = laptop.fail(
        "setup.join_answer",
        json!({"yes": true, "check": "123 456"}),
    );
    assert_eq!(nobody.code, Code::NotReady);
    let code = desk.ask("computers.add_start", json!({}))["code"].clone();
    let join = json!({"code": code, "place": place, "computer_name": "Laptop"});
    laptop.ask("setup.join_start", join);
    // Nobody has seen a number yet.
    let early = laptop.fail("setup.join_answer", json!({"yes": true}));
    assert_eq!(early.code, Code::Changed);
    laptop.ask("setup.join_status", json!({}));
    let check = desk.ask("computers.add_status", json!({}))["check"].clone();
    let shown = laptop.ask("setup.join_status", json!({}));
    assert_eq!(shown, json!({"state": "asking", "check": check}));

    let other = if check == "123 456" {
        "123 457"
    } else {
        "123 456"
    };
    for wrong in [json!({"yes": true}), json!({"yes": true, "check": other})] {
        assert_eq!(
            desk.fail("computers.add_answer", wrong.clone()).code,
            Code::Changed
        );
        assert_eq!(laptop.fail("setup.join_answer", wrong).code, Code::Changed);
    }
    assert_eq!(laptop.ask("setup.join_status", json!({})), shown);

    // A no on one side is a no on both.
    laptop.ask("setup.join_answer", json!({"yes": false}));
    let late = desk.ask("computers.add_answer", json!({"yes": true, "check": check}));
    assert_eq!(late["state"], "refused");
    for (pc, method) in [
        (&desk, "computers.add_status"),
        (&laptop, "setup.join_status"),
    ] {
        let state = pc.ask(method, json!({}));
        assert_eq!(
            (&state["state"], &state["check"]),
            (&json!("refused"), &Value::Null)
        );
    }
    assert_eq!(laptop.state()["phase"], "new");
    let list = desk.ask("computers.list", json!({}));
    assert_eq!(list["computers"].as_array().unwrap().len(), 1);
    // The next try works.
    desk.let_in(&laptop, "Laptop", &place);
}

#[test]
fn places_for_the_copy() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let (desk, other) = (Computer::ready("Desk"), Computer::ready("Other"));
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let answer = other.ask("copy.check", json!({"place": place}));
    assert_eq!(
        (&answer["ok"], &answer["has_brain"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(answer["problem"]["code"], "other_brain");
    let refused = other.fail("copy.set", json!({"place": place}));
    assert_eq!(refused.code, Code::OtherBrain);
    assert_eq!(other.ask("copy.get", json!({}))["place"], Value::Null);

    // A folder with other files in it gets a folder for the copy.
    let full = tempfile::tempdir().unwrap();
    fs::write(full.path().join("letter.txt"), "Dear Sir or Madam").unwrap();
    let full_place = Computer::place(&full);
    let answer = desk.ask("copy.check", json!({"place": full_place}));
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(fs::read_dir(full.path()).unwrap().count(), 1);
    desk.ask("copy.set", json!({"place": full_place}));
    desk.app.work_once();
    assert!(
        full.path()
            .join("Mytopus encrypted copy/mytopus.json")
            .is_file()
    );
    assert_eq!(fs::read_dir(full.path()).unwrap().count(), 2);

    let missing = json!({"type": "folder", "path": full.path().join("nowhere")});
    let answer = desk.ask("copy.check", json!({"place": missing}));
    assert_eq!(answer["problem"]["code"], "not_found");
    let relative = desk.ask(
        "copy.check",
        json!({"place": {"type": "folder", "path": "here"}}),
    );
    assert_eq!(relative["problem"]["code"], "invalid");

    // Without a place, everything stays on this computer.
    desk.ask("copy.set", json!({"place": null}));
    assert_eq!(desk.state()["copy"]["on"], false);
    desk.ask("copy.now", json!({}));
    desk.app.work_once();

    // The folder in it is found again, so nobody else's copy gets mixed up with it.
    let refused = other.fail("copy.set", json!({"place": Computer::place(&full)}));
    assert_eq!(refused.code, Code::OtherBrain);
}

#[test]
fn a_drive_that_is_gone_is_reported_and_comes_back() {
    let storage = tempfile::tempdir().unwrap();
    let folder = storage.path().join("drive");
    fs::create_dir(&folder).unwrap();
    let place = json!({"type": "folder", "path": folder});
    let desk = Computer::ready("Desk");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let aside = storage.path().join("aside");
    fs::rename(&folder, &aside).unwrap();
    desk.save("fact", "Coffee", "No sugar.");
    desk.app.work_once();
    let copy = desk.state()["copy"].clone();
    assert!(copy["problem"]["message"].is_string(), "{copy}");
    assert_eq!(copy["problem"]["code"], "offline");
    fs::rename(&aside, &folder).unwrap();
    desk.app.work_once();
    assert_eq!(desk.state()["copy"]["problem"], Value::Null);
}

#[test]
fn a_damaged_brain_does_not_stand_in_the_way_of_the_kit() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let mut desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}))["kit"].clone();
    desk.save("fact", "Coffee", "No sugar in the coffee.");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let open =
        |key: &Value, put_aside: bool| json!({"key": key, "place": place, "put_aside": put_aside});
    // A brain that works is never put aside.
    let create = json!({"computer_name": "Desk", "put_aside": true});
    for (request, params) in [
        ("setup.recover_open", open(&kit["key"], true)),
        ("setup.create", create),
    ] {
        assert_eq!(desk.fail(request, params).code, Code::Exists);
    }

    let file = desk.dir.path().join("home/vault/genesis.json");
    let whole = fs::read(&file).unwrap();
    fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    desk.restart();
    let state = desk.state();
    assert_eq!(state["phase"], "damaged", "{state}");
    assert_eq!(state["notices"].as_array().unwrap().len(), 1);
    // Only if the person knows about it. And whatever goes wrong, nothing is lost.
    assert_ne!(
        desk.fail("setup.recover_open", open(&kit["key"], false))
            .code,
        Code::Exists
    );
    let other_kit = Computer::new().ask("setup.create", json!({"computer_name": "X"}));
    let wrong = desk.fail("setup.recover_open", open(&other_kit["kit"]["key"], true));
    assert_eq!(wrong.code, Code::Wrong);
    assert_eq!(desk.state()["phase"], "damaged");
    // If the old one works again while the person thinks, it stays.
    desk.ask("setup.recover_open", open(&kit["key"], true));
    fs::write(&file, &whole).unwrap();
    let finish = json!({"computer_name": "Desk", "remove": []});
    assert_eq!(desk.fail("setup.recover", finish).code, Code::Exists);
    assert_eq!(desk.titles(), ["Coffee"]);

    fs::write(&file, "").unwrap();
    desk.restart();
    desk.recover("Desk", &kit["key"], &place, &["Desk"]);
    assert_eq!(names(&desk), ["Desk"]);
    assert_eq!(desk.state()["phase"], "ready");
    assert_eq!(desk.titles(), ["Coffee"]);
    let home = desk.dir.path().join("home");
    let names = fs::read_dir(&home).unwrap().map(|entry| entry.unwrap());
    let old: Vec<_> = names
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("old-"))
        .collect();
    assert_eq!(old.len(), 1);
    assert!(old[0].path().join("vault/ops").is_dir());
    assert!(!home.join("setting-up").exists());

    // The key of this computer is lost.
    fs::remove_file(home.join("device.json")).unwrap();
    assert_eq!(desk.state()["phase"], "locked");
    desk.recover("Desk", &kit["key"], &place, &["Desk"]);
    assert_eq!(desk.titles(), ["Coffee"]);
}

#[test]
fn some_notices_stay_until_they_are_closed() {
    let pc = Computer::ready("Desk");
    fs::write(pc.dir.path().join("home/config.json"), "{\"theme\": \"dar").unwrap();
    let notices = pc.state()["notices"].clone();
    assert_eq!(
        (&notices[0]["id"], &notices[0]["can_close"]),
        (&json!("settings"), &json!(true))
    );
    pc.ask("notices.close", json!({"id": "something else"}));
    assert_eq!(pc.state()["notices"], notices);
    pc.ask("notices.close", json!({"id": "settings"}));
    assert_eq!(pc.state()["notices"], json!([]));
}

/// The ids of all notices that this computer shows.
fn notices(pc: &Computer) -> Vec<String> {
    let state = pc.state();
    let list = state["notices"].as_array().unwrap().iter();
    let ids = list.map(|notice| notice["id"].as_str().unwrap().to_owned());
    ids.collect()
}

/// The files of contents that are too large for the shared file.
fn large_contents(pc: &Computer) -> Vec<PathBuf> {
    let blobs = pc.dir.path().join("home/vault/blobs");
    let files = walkdir::WalkDir::new(blobs).min_depth(2).into_iter();
    let files = files.map(|entry| entry.unwrap().into_path());
    files.filter(|path| path.extension().is_none()).collect()
}

#[test]
fn a_text_that_is_nowhere_is_reported_until_another_computer_brings_it_back() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::ready("Desk");
    let text = "All about coffee. ".repeat(1100);
    let id = desk.save("instruction", "Coffee", text.trim());
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);

    // Here the text is damaged, and the copy is gone.
    let [file] = &large_contents(&desk)[..] else {
        panic!("there is one large text");
    };
    fs::write(file, "damaged").unwrap();
    for pack in fs::read_dir(storage.path().join("packs")).unwrap() {
        fs::remove_file(pack.unwrap().path()).unwrap();
    }
    for _ in 0..2 {
        desk.app.work_once();
    }
    let status = desk.dir.path().join("home/status.json");
    let read = || serde_json::from_slice::<Value>(&fs::read(&status).unwrap()).unwrap();
    assert_eq!(read()["lost"]["count"], 1);
    assert_eq!(notices(&desk), [""; 0], "it could still be on its way");

    // An hour later.
    let mut later = read();
    let since = later["lost"]["since"].as_i64().unwrap();
    later["lost"]["since"] = json!(since - 60 * 60 * 1000);
    fs::write(&status, later.to_string()).unwrap();
    desk.app.work_once();
    assert_eq!(notices(&desk), ["lost"]);
    desk.ask("notices.close", json!({"id": "lost"}));
    desk.app.work_once();
    assert_eq!(notices(&desk), [""; 0], "the person knows it already");

    laptop.app.work_once();
    desk.app.work_once();
    let lost = json!({"count": 0, "since": since - 60 * 60 * 1000, "known": 0});
    assert_eq!(read()["lost"], lost);
    let found = desk.ask("items.get", json!({"id": id}));
    assert_eq!(found["text"], text.trim());
}

#[test]
fn others_hear_of_new_computers_and_kits() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::ready("Desk");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let mut laptop = desk.invite("Laptop", &place);
    let phone = desk.invite("Phone", &place);
    for pc in [&desk, &laptop, &phone] {
        pc.app.work_once();
    }
    // The person has just done that on the desk, and the new computer comes after everybody else.
    assert_eq!((notices(&desk), notices(&phone)), (vec![], vec![]));
    let id = phone.state()["computer"]["id"].clone();
    let new = format!("computer:{}", id.as_str().unwrap());
    assert_eq!(notices(&laptop), std::slice::from_ref(&new));
    let notice = laptop.state()["notices"][0].clone();
    assert!(notice["message"].as_str().unwrap().contains("“Phone”"));
    assert_eq!(
        (&notice["level"], &notice["can_close"]),
        (&json!("warn"), &json!(true))
    );

    laptop.restart();
    assert_eq!(notices(&laptop).len(), 1, "it stays until it is closed");
    let before = laptop.state()["revision"].clone();
    laptop.ask("notices.close", json!({"id": new}));
    assert_ne!(laptop.state()["revision"], before);
    laptop.app.work_once();
    laptop.restart();
    assert_eq!(notices(&laptop), Vec::<String>::new());

    let kit = desk.ask("recovery.new", json!({}))["kit"].clone();
    desk.ask("recovery.confirm", json!({"typed": last_letters(&kit)}));
    for pc in [&desk, &laptop, &phone] {
        pc.app.work_once();
    }
    assert_eq!(notices(&desk), Vec::<String>::new());
    for pc in [&laptop, &phone] {
        let [kit] = &notices(pc)[..] else {
            panic!("there should be one notice");
        };
        assert!(kit.starts_with("kit:"), "{kit}");
        pc.ask("notices.close", json!({"id": kit}));
        assert_eq!(notices(pc), Vec::<String>::new());
    }

    // Whoever is gone again is no danger any more.
    let tablet = desk.invite("Tablet", &place);
    let id = tablet.state()["computer"]["id"].clone();
    desk.ask("computers.remove", json!({"id": id}));
    desk.app.work_once();
    laptop.app.work_once();
    assert_eq!(notices(&laptop), Vec::<String>::new());

    // Nobody is accused after the settings were damaged.
    std::fs::write(laptop.dir.path().join("home/config.json"), "{").unwrap();
    assert_eq!(notices(&laptop), ["settings"]);
    assert_eq!(notices(&laptop), ["settings"]);
}
