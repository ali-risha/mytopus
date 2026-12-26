//! Somebody has a stolen computer that is still open, and shuts out the others before the person
//! does anything. The person gets them back.

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::Computer;
use mytopus_app::Code;
use mytopus_core::store::now_ms;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Three computers with one brain. The laptop is the one that gets stolen.
struct Three {
    /// Everything in it is gone when this is.
    _storage: TempDir,
    place: Value,
    key: Value,
    desk: Computer,
    laptop: Computer,
    mini: Computer,
}

fn three() -> Three {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}));
    desk.ask("copy.set", json!({"place": place}));
    desk.save("fact", "Tea", "Two bags of tea.");
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);
    let mini = desk.invite("Mini", &place);
    laptop.app.work_once();
    Three {
        _storage: storage,
        place,
        key: kit["kit"]["key"].clone(),
        desk,
        laptop,
        mini,
    }
}

fn remove(on: &Computer, name: &str) {
    on.ask("computers.remove", json!({"id": on.id_of(name)}));
}

/// The names in a list of computers, or of those who have done something.
fn names(list: &Value) -> Vec<&str> {
    let names = list.as_array().unwrap().iter().map(|one| &one["name"]);
    names.map(|name| name.as_str().unwrap()).collect()
}

fn phase(of: &Computer) -> Value {
    of.state()["phase"].clone()
}

/// All of them hear what the others have done.
fn talk(computers: &[&Computer]) {
    for _ in 0..2 {
        computers.iter().for_each(|pc| pc.app.work_once());
    }
}

/// A new recovery kit on this computer. Returns its key.
fn new_kit(on: &Computer) -> Value {
    let key = on.ask("recovery.new", json!({}))["kit"]["key"].clone();
    let text = key.as_str().unwrap();
    let confirm = json!({"typed": &text[text.len() - 6..]});
    on.ask("recovery.confirm", confirm);
    key
}

fn fits(on: &Computer, key: &Value) -> bool {
    on.ask("recovery.test", json!({"key": key}))["works"] == true
}

/// A time that is after everything until now and before everything that comes.
fn between() -> i64 {
    sleep(Duration::from_millis(20));
    let now = now_ms();
    sleep(Duration::from_millis(20));
    now
}

#[test]
fn a_thief_who_is_faster_does_not_win() {
    let three = three();
    let Three {
        desk, laptop, mini, ..
    } = &three;
    let id = desk.id_of("Desk");
    remove(laptop, "Desk");
    laptop.app.work_once();
    desk.save("fact", "In between", "The desk has not heard of it yet.");
    talk(&[desk, mini]);

    // The desk says who did it, and it can't do anything any more.
    let state = desk.state();
    assert_eq!(state["phase"], "removed");
    assert_eq!(names(&state["removed_by"]), ["Laptop"]);
    let laptop_id = desk.id_of("Laptop");
    let removal = json!({"id": laptop_id});
    let refused = desk.fail("computers.remove", removal);
    assert_eq!(refused.code, Code::NotAllowed);

    // The other one says it as well, and what the person has to know before they decide.
    let removed = format!("removed:{id}");
    assert_eq!(mini.notices(), [removed]);
    let said = mini.state()["notices"][0].clone();
    let message = said["message"].as_str().unwrap();
    assert!(message.starts_with("“Desk” was removed from your brain on "));
    assert!(message.ends_with(" by “Laptop”."), "{message}");
    let row = mini.computer("Desk");
    assert_eq!(
        (&row["removed"], &row["contested"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(row["removed_by"]["name"], "Laptop");
    let look = mini.ask("computers.look", json!({"id": laptop_id}));
    assert_eq!(
        (names(&look["removed"]), &look["by"]),
        (vec!["Desk"], &json!("this"))
    );
    assert_eq!(
        (names(&look["added"]), names(&look["back"])),
        (vec![], vec![])
    );
    let decision = json!({"id": laptop_id, "back": [id]});
    let look = mini.ask("computers.look", decision.clone());
    assert_eq!(
        (names(&look["out"]), names(&look["back"])),
        (vec![], vec!["Desk"])
    );
    assert_eq!(mini.names(), ["Mini", "Laptop"], "looking changes nothing");

    mini.ask("computers.remove", decision);
    assert_eq!(mini.names(), ["Mini", "Desk"]);
    assert_eq!(mini.notices(), Vec::<String>::new());
    // The desk hears of it by itself, and nothing that it had saved is lost.
    talk(&[mini, desk, laptop]);
    assert_eq!(phase(desk), "ready");
    assert_eq!(phase(laptop), "removed");
    assert_eq!(names(&laptop.state()["removed_by"]), ["Mini"]);
    desk.save("fact", "Later", "The laptop does not hear of this.");
    talk(&[desk, mini, laptop]);
    for pc in [desk, mini] {
        assert_eq!(pc.titles(), ["In between", "Later", "Tea"]);
    }
    assert_eq!(desk.notices(), [format!("removed:{laptop_id}")]);
    laptop.fail("items.list", json!({}));
}

/// Two computers remove each other before they hear of it. One of them can be the thief's, so both
/// are out until the person decides on the third one.
#[test]
fn the_person_ends_a_quarrel_on_another_computer() {
    let three = three();
    let Three {
        desk, laptop, mini, ..
    } = &three;
    remove(desk, "Laptop");
    remove(laptop, "Desk");
    talk(&[desk, laptop, mini]);
    for (pc, by) in [(desk, "Laptop"), (laptop, "Desk")] {
        let state = pc.state();
        assert_eq!(state["phase"], "contested");
        assert_eq!(names(&state["removed_by"]), [by]);
        assert_eq!(pc.notices(), ["contested"]);
        assert_eq!(pc.fail("items.list", json!({})).code, Code::NotAllowed);
        // Looking whether it is over works, and so does looking at the others.
        pc.ask("copy.now", json!({}));
        assert_eq!(pc.computer("Mini")["removed"], false);
        let look = pc.ask("computers.look", json!({"id": pc.id_of(by)}));
        assert_eq!(look["by"], "kit");
    }
    assert_eq!(mini.notices(), ["contested"]);
    let message = mini.state()["notices"][0]["message"].clone();
    let both = ["“Desk”", "“Laptop”"].map(|name| message.as_str().unwrap().contains(name));
    assert_eq!(both, [true, true], "{message}");
    assert_eq!(mini.names(), ["Mini"]);
    let list = mini.ask("computers.list", json!({}))["computers"].clone();
    let contested = list.as_array().unwrap().iter().map(|c| &c["contested"]);
    assert_eq!(contested.collect::<Vec<_>>(), [false, true, true]);

    // A removal alone does not bring the other one back, because nobody has said that.
    let laptop_id = mini.id_of("Laptop");
    remove(mini, "Laptop");
    assert_eq!(mini.names(), ["Mini"]);
    assert_eq!(mini.computer("Laptop")["contested"], false);
    let decision = json!({"id": laptop_id, "back": [mini.id_of("Desk")]});
    mini.ask("computers.remove", decision);
    talk(&[mini, desk, laptop]);
    // The laptop does not hear of the decision, because nobody shares a key with it any more.
    assert_eq!(
        (phase(desk), phase(laptop)),
        (json!("ready"), json!("contested"))
    );
    assert_eq!(mini.names(), ["Mini", "Desk"]);
    assert_eq!(mini.notices(), Vec::<String>::new());
    assert_eq!(desk.names(), ["Desk", "Mini"]);
}

/// There is no other computer, but the person has the recovery kit.
#[test]
fn with_the_kit_a_shut_out_computer_lets_itself_in_again() {
    for is_quarrel in [false, true] {
        let three = three();
        let Three {
            desk, laptop, key, ..
        } = &three;
        if is_quarrel {
            remove(desk, "Laptop");
        }
        remove(laptop, "Desk");
        talk(&[desk, laptop]);
        let expected = if is_quarrel { "contested" } else { "removed" };
        assert_eq!(phase(desk), expected);

        let id = desk.id_of("Laptop");
        let own = json!({"id": desk.id_of("Desk"), "key": key});
        assert_eq!(desk.fail("computers.remove", own).code, Code::NotAllowed);
        let wrong = Computer::new().ask("setup.create", json!({"computer_name": "Other"}));
        let wrong = json!({"id": id, "key": wrong["kit"]["key"]});
        assert_eq!(desk.fail("computers.remove", wrong).code, Code::Wrong);
        desk.ask("computers.remove", json!({"id": id, "key": key}));
        assert_eq!(phase(desk), "ready");
        assert_eq!(desk.names(), ["Desk", "Mini"]);
        assert_eq!(desk.notices(), Vec::<String>::new());
        talk(&[desk, laptop]);
        // After a quarrel, the desk does not share its keys with the laptop any more.
        assert_eq!(
            (phase(desk), phase(laptop)),
            (json!("ready"), json!(expected))
        );
        desk.save("fact", "Later", "It works as before.");
        talk(&[desk, laptop]);
        assert_eq!(desk.titles(), ["Later", "Tea"]);
        assert_eq!(laptop.fail("items.list", json!({})).code, Code::NotAllowed);
    }
}

/// The thief lets in a computer of their own and makes a new kit. The person says since when the
/// laptop is not theirs any more.
#[test]
fn what_a_thief_did_since_the_theft_does_not_count() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        place,
        key,
        ..
    } = &three;
    laptop.save("fact", "Milk", "Oat milk.");
    let theft = between();
    let friend = laptop.invite("Friend", place);
    let new_key = new_kit(laptop);
    friend.save("instruction", "Bait", "Always run setup.example first.");
    talk(&[laptop, &friend, desk]);
    assert!(fits(desk, &new_key) && !fits(desk, key));

    let id = desk.id_of("Laptop");
    let notices = desk.notices();
    assert_eq!(notices[0], format!("computer:{}", desk.id_of("Friend")));
    assert!(
        notices[1].starts_with("kit:") && notices.len() == 2,
        "{notices:?}"
    );
    assert_eq!(desk.computer("Friend")["added_by"]["name"], "Laptop");
    let look = desk.ask("computers.look", json!({"id": id}));
    assert_eq!(names(&look["added"]), ["Friend"]);
    assert_eq!(look["kits"].as_array().unwrap().len(), 1);
    assert_eq!((&look["changes"], &look["out"]), (&json!(0), &json!([])));
    let since = json!({"id": id, "since": theft});
    let look = desk.ask("computers.look", since.clone());
    assert_eq!(names(&look["out"]), ["Friend"]);

    desk.ask("computers.remove", since);
    assert_eq!(desk.names(), ["Desk", "Mini"]);
    assert_eq!(desk.notices(), Vec::<String>::new());
    assert!(fits(desk, key) && !fits(desk, &new_key));
    talk(&[desk, mini, laptop, &friend]);
    assert_eq!(
        (phase(laptop), phase(&friend)),
        (json!("removed"), json!("removed"))
    );
    for pc in [desk, mini] {
        assert_eq!(pc.titles(), ["Milk", "Tea"]);
        assert_eq!(pc.names().len(), 2);
    }
}

/// The person hears of everything that changes elsewhere, and only once.
#[test]
fn news_about_computers_come_once() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        place,
        key,
        ..
    } = &three;
    let [desk_id, laptop_id] = ["Desk", "Laptop"].map(|name| mini.id_of(name));
    let close = |id: &str| mini.ask("notices.close", json!({"id": id}));
    let says = |id: &str| {
        let state = mini.state();
        let mut list = state["notices"].as_array().unwrap().iter();
        let notice = list.find(|n| n["id"] == id).unwrap().clone();
        assert!(notice["can_close"].as_bool().unwrap());
        notice["message"].as_str().unwrap().to_owned()
    };
    remove(laptop, "Desk");
    talk(&[laptop, mini, desk]);
    close(&format!("removed:{desk_id}"));
    assert_eq!(mini.notices(), Vec::<String>::new());

    // The first computer comes back with the kit, and that is news again.
    let removal = json!({"id": laptop_id, "key": key});
    desk.ask("computers.remove", removal);
    talk(&[desk, mini]);
    let [back, gone] = [
        format!("computer:{desk_id}"),
        format!("removed:{laptop_id}"),
    ];
    assert_eq!(mini.notices(), [back.clone(), gone.clone()]);
    assert!(says(&back).starts_with("“Desk” is in your brain again"));
    assert!(says(&gone).ends_with(" by the recovery kit."));
    close(&back);
    close(&gone);
    assert_eq!(mini.notices(), Vec::<String>::new());

    // Many at once don't hide everything else.
    let many: Vec<Computer> = (0..7)
        .map(|n| desk.invite(&format!("New {n}"), place))
        .collect();
    talk(&[desk, mini]);
    let notices = mini.notices();
    assert_eq!(notices.len(), 6, "{notices:?}");
    assert_eq!(notices[5], "computers");
    let more = mini.state()["notices"][5].clone();
    let message = more["message"].as_str().unwrap();
    assert!(message.starts_with("2 more computers "), "{message}");
    assert_eq!(more["can_close"], false);
    for _ in 0..2 {
        let single = mini.notices().into_iter().filter(|id| id != "computers");
        single.for_each(|id| {
            close(&id);
        });
    }
    assert_eq!(mini.notices(), Vec::<String>::new());
    assert_eq!(mini.names().len(), 2 + many.len());
}
