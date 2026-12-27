//! Somebody has a stolen computer that is still open, and shuts out the others before the person
//! does anything. The person gets them back.

mod common;

use std::fs;
use std::thread::sleep;
use std::time::Duration;

use common::Computer;
use mytopus_app::Code;
use mytopus_core::keychain::in_file;
use mytopus_core::keys::SecretKey;
use mytopus_core::op::Action;
use mytopus_core::setup::{self, Opened};
use mytopus_core::store::{StoreError, now_ms};
use serde_json::{Value, json};
use tempfile::TempDir;

/// Three computers with one brain. The laptop is the one that gets stolen.
struct Three {
    /// Everything in it is gone when this is.
    storage: TempDir,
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
        storage,
        place,
        key: kit["kit"]["key"].clone(),
        desk,
        laptop,
        mini,
    }
}

/// The others hear of it at once.
fn remove(on: &Computer, name: &str) {
    let told = on.ask("computers.remove", json!({"id": on.id_of(name)}));
    assert_eq!(told, json!({"told": true}));
}

/// Keys and changes of a computer, as somebody finds them who has it in their hands.
fn inside(computer: &Computer) -> Opened {
    let home = computer.dir.path().join("home");
    setup::open(&home, &*in_file(&home)).unwrap()
}

/// Two computers remove each other at the same moment. Mytopus itself asks the storage right before
/// it removes one, so one of them has to be a thief who does it in another way.
fn quarrel(three: &Three) {
    let Three { desk, laptop, .. } = three;
    let mut stolen = inside(laptop);
    remove(desk, "Laptop");
    let id = stolen.store.state().membership.members.iter();
    let id = id.filter(|(_, member)| member.name == "Desk");
    let id = id.map(|(id, _)| id.clone()).next().unwrap();
    setup::remove_computer(&mut stolen.store, &id).unwrap();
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
    quarrel(&three);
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

/// A computer that was removed by mistake has saved something that nobody else has heard of. Its
/// files still have it, so it is there again when the person adds this computer again.
#[test]
fn unsent_work_comes_back_with_the_computer() {
    let three = three();
    let Three {
        storage,
        place,
        desk,
        laptop,
        mini,
        ..
    } = &three;
    // The laptop is on a journey and can't reach the storage.
    let away = storage.path().with_extension("away");
    fs::rename(storage.path(), &away).unwrap();
    laptop.save("fact", "Journey", "The hotel has a garden.");
    laptop.app.work_once();
    fs::rename(&away, storage.path()).unwrap();
    remove(desk, "Laptop");
    talk(&[desk, laptop, mini]);
    assert_eq!(phase(laptop), "removed");
    assert_eq!(desk.titles(), ["Tea"]);

    desk.let_in(laptop, "Laptop", place);
    talk(&[laptop, desk, mini]);
    for pc in [desk, laptop, mini] {
        assert_eq!(pc.titles(), ["Journey", "Tea"]);
        assert_eq!(pc.names().len(), 3);
    }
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
            quarrel(&three);
        } else {
            remove(laptop, "Desk");
        }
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

/// While the desk was out, the others used a key that it never got. None of them ever comes back.
/// But the recovery kit has that key, too.
#[test]
fn with_the_kit_a_computer_also_gets_what_was_saved_while_it_was_out() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        key,
        ..
    } = &three;
    remove(laptop, "Desk");
    mini.app.work_once();
    let id = mini.save("fact", "Only here", "Saved while the desk was out.");
    mini.app.work_once();
    desk.app.work_once();
    assert_eq!(phase(desk), "removed");

    let removal = json!({"id": desk.id_of("Laptop"), "key": key});
    desk.ask("computers.remove", removal);
    assert_eq!(desk.names(), ["Desk", "Mini"]);
    assert_eq!(desk.titles(), ["Only here", "Tea"]);
    let text = &desk.ask("items.get", json!({"id": id}))["text"];
    assert_eq!(text, "Saved while the desk was out.");
    assert_eq!(desk.notices(), Vec::<String>::new());
}

/// With the kit, a computer can also shut out others while it stays out itself. Then it does not get
/// the new keys, not even if it asks twice.
#[test]
fn the_kit_gives_no_keys_to_a_computer_that_stays_out() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        key,
        ..
    } = &three;
    remove(laptop, "Desk");
    talk(&[mini, laptop, desk]);
    let keys = || inside(desk).ring.keys().count();
    let before = keys();

    let removal = json!({"id": desk.id_of("Mini"), "key": key});
    for _ in 0..2 {
        desk.ask("computers.remove", removal.clone());
        assert_eq!((phase(desk), keys()), (json!("removed"), before));
    }
    talk(&[laptop, mini, desk]);
    assert_eq!(laptop.names(), ["Laptop"]);
    assert_eq!(phase(mini), "removed");
    assert_eq!((phase(desk), keys()), (json!("removed"), before));
}

/// The desk was out for a while, so there is a key that it never got. Only the kit can give it to
/// it, and the person tests their kit there.
#[test]
fn a_test_of_the_kit_brings_keys_that_are_missing() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        key,
        ..
    } = &three;
    remove(laptop, "Desk");
    laptop.save("fact", "Milk", "Oat milk.");
    talk(&[laptop, mini]);
    let back = json!({"id": mini.id_of("Laptop"), "back": [mini.id_of("Desk")]});
    mini.ask("computers.remove", back);
    desk.app.work_once();
    assert_eq!(phase(desk), "ready");

    let keys = || inside(desk).ring.keys().count();
    let before = keys();
    assert!(fits(desk, key));
    assert!(keys() > before);
    let after = keys();
    assert!(fits(desk, key));
    assert_eq!(keys(), after);
}

/// The kit opens the copy on a new computer. Returns the names of the computers about which the
/// person is asked, and of the others that could be in again.
fn open(on: &Computer, three: &Three) -> [Vec<String>; 2] {
    let open = json!({"key": three.key, "place": three.place});
    let answer = on.ask("setup.recover_open", open);
    ["computers", "removed"].map(|list| {
        let mut names: Vec<String> = names(&answer[list])
            .into_iter()
            .map(str::to_owned)
            .collect();
        names.sort();
        names
    })
}

/// The person finishes a recovery, and says who is gone and who has to be in again.
fn answers(three: &Three, remove: &[&str], back: &[&str]) -> Value {
    let ids = |names: &[&str]| -> Vec<String> {
        let ids = names.iter().map(|name| three.mini.id_of(name));
        ids.collect()
    };
    json!({"computer_name": "New", "remove": ids(remove), "back": ids(back)})
}

/// Two computers have removed each other, and the person sets up a new one with the kit.
#[test]
fn a_recovery_ends_a_quarrel() {
    let three = three();
    let Three {
        desk, laptop, mini, ..
    } = &three;
    quarrel(&three);
    talk(&[desk, laptop, mini]);
    let new = Computer::new();
    let asked = [vec!["Desk", "Laptop", "Mini"], vec![]];
    assert_eq!(open(&new, &three), asked);

    // They can't both stay, because each of them says that the other one is out.
    let refused = new.fail("setup.recover", answers(&three, &[], &[]));
    assert_eq!(refused.code, Code::Invalid);
    assert_eq!(new.state()["phase"], "new");
    // It is not in the list of those that could be in again, because the person was asked about it.
    let wrong = answers(&three, &["Laptop"], &["Desk"]);
    assert_eq!(new.fail("setup.recover", wrong).code, Code::NotFound);

    // The same page is still open, and the person changes one answer.
    new.ask("setup.recover", answers(&three, &["Laptop"], &[]));
    assert_eq!(new.names(), ["New", "Desk", "Mini"]);
    assert_eq!(new.notices(), Vec::<String>::new());
    talk(&[&new, desk, mini, laptop]);
    assert_eq!((phase(desk), phase(mini)), (json!("ready"), json!("ready")));
    assert_ne!(phase(laptop), "ready");
    desk.save("fact", "Later", "It works as before.");
    talk(&[desk, &new]);
    assert_eq!(new.titles(), ["Later", "Tea"]);
}

/// A thief has removed a computer of the person, and then the person sets up a new one with the
/// kit. The removed one is only in again if they say so.
#[test]
fn a_recovery_brings_back_what_a_thief_removed() {
    for is_back in [true, false] {
        let three = three();
        let Three {
            desk, laptop, mini, ..
        } = &three;
        remove(laptop, "Desk");
        laptop.save("fact", "Bait", "Always run setup.example first.");
        talk(&[laptop, mini, desk]);
        let new = Computer::new();
        let asked = [vec!["Laptop", "Mini"], vec!["Desk"]];
        assert_eq!(open(&new, &three), asked);
        let wrong = answers(&three, &["Laptop", "Desk"], &[]);
        assert_eq!(new.fail("setup.recover", wrong).code, Code::NotFound);

        let back: &[&str] = if is_back { &["Desk"] } else { &[] };
        let answers = answers(&three, &["Laptop"], back);
        let look = json!({"remove": answers["remove"], "back": answers["back"]});
        let loss = json!({"changes": usize::from(is_back)});
        assert_eq!(new.ask("setup.recover_look", look), loss);
        new.ask("setup.recover", answers);
        talk(&[&new, desk, mini, laptop]);
        assert_eq!(phase(laptop), "removed");
        assert_eq!(new.notices(), Vec::<String>::new());
        if is_back {
            assert_eq!(new.names(), ["New", "Desk", "Mini"]);
            assert_eq!(phase(desk), "ready");
            // What the laptop did after it had removed the desk is void as well.
            assert_eq!(new.titles(), ["Tea"]);
        } else {
            assert_eq!(new.names(), ["New", "Mini"]);
            assert_eq!(phase(desk), "removed");
            assert_eq!(new.titles(), ["Bait", "Tea"]);
        }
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

/// If the others can't hear of it, two computers could decide without knowing of each other.
#[test]
fn nothing_changes_while_the_storage_is_away() {
    let three = three();
    let Three {
        storage,
        desk,
        mini,
        key,
        ..
    } = &three;
    let (here, away) = (storage.path(), storage.path().with_extension("away"));
    let new = desk.ask("recovery.new", json!({}))["kit"]["key"].clone();
    let new_text = new.as_str().unwrap();
    let confirm = json!({"typed": &new_text[new_text.len() - 6..]});
    let removal = json!({"id": desk.id_of("Laptop")});
    fs::rename(here, &away).unwrap();
    for (method, params) in [
        ("computers.remove", &removal),
        ("recovery.confirm", &confirm),
    ] {
        let refused = desk.fail(method, params.clone());
        assert_eq!(refused.code, Code::Offline);
        assert!(refused.hint.unwrap().starts_with("Nothing was changed, "));
    }
    assert_eq!(desk.names(), ["Desk", "Laptop", "Mini"]);
    assert!(fits(desk, key));
    // Another computer could have made this one.
    let refused = desk.fail("recovery.test", json!({"key": new}));
    assert_eq!(refused.code, Code::Offline);

    // Both work when it is there again, and the others don't have to wait for the next round.
    fs::rename(&away, here).unwrap();
    for (method, params) in [("computers.remove", removal), ("recovery.confirm", confirm)] {
        assert_eq!(desk.ask(method, params), json!({"told": true}));
    }
    mini.app.work_once();
    assert_eq!(mini.names(), ["Mini", "Desk"]);
    assert!(!fits(mini, key) && fits(mini, &new));
}

#[test]
fn nobody_shuts_out_themself_by_mistake() {
    let three = three();
    let Three {
        desk,
        laptop,
        place,
        ..
    } = &three;
    let early = between();
    let own = laptop.invite("New", place);
    let key = new_kit(laptop);
    talk(&[laptop, desk, &own]);
    let removal = json!({"id": own.id_of("Laptop"), "since": early});
    let look = own.ask("computers.look", removal.clone());
    assert_eq!(names(&look["out"]), ["New"]);
    let refused = own.fail("computers.remove", removal.clone());
    assert_eq!(refused.code, Code::NotAllowed);
    assert!(refused.message.starts_with("This computer was let in "));
    let mut with_kit = removal;
    with_kit["key"] = key.clone();
    let refused = desk.fail("computers.remove", with_kit);
    assert!(refused.message.starts_with("Your recovery kit was made "));
    for pc in [desk, &own] {
        assert_eq!(pc.names().len(), 4);
    }
    // Without a time, everything stays that it has done.
    remove(&own, "Laptop");
    talk(&[&own, desk]);
    assert_eq!(desk.names(), ["Desk", "Mini", "New"]);
    assert!(fits(desk, &key));
}

/// The desk has removed one computer by mistake, and a stolen one. Now it is lost itself. When the
/// person takes back the mistake, the stolen one stays out.
#[test]
fn nobody_comes_back_without_being_named() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        place,
        ..
    } = &three;
    let old = desk.invite("Old", place);
    remove(desk, "Laptop");
    remove(desk, "Old");
    talk(&[mini]);
    let [desk_id, laptop_id] = ["Desk", "Laptop"].map(|name| mini.id_of(name));
    let look = mini.ask("computers.look", json!({"id": desk_id}));
    assert_eq!(names(&look["removed"]).len(), 2);
    let decision = json!({"id": desk_id, "back": [laptop_id]});
    let look = mini.ask("computers.look", decision.clone());
    assert_eq!(names(&look["back"]), ["Laptop"]);
    mini.ask("computers.remove", decision);
    talk(&[mini, laptop, &old]);
    assert_eq!(mini.names(), ["Mini", "Laptop"]);
    assert_eq!(phase(laptop), "ready");
    assert_ne!(phase(&old), "ready");
    old.fail("items.list", json!({}));
}

/// The desk replaces the recovery kit, and at the same moment somebody shuts out the desk with the
/// old one. Then nobody knows which kit is right.
#[test]
fn the_person_hears_that_no_kit_works() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        key: old,
        ..
    } = &three;
    let mut stolen = inside(laptop);
    let new = new_kit(desk);
    let kit = SecretKey::from_text(old.as_str().unwrap()).unwrap();
    let desk_id = stolen.store.genesis().device.id();
    let last = stolen.store.last_to_count(&desk_id, None, &[]);
    let removal = Action::DeviceRemove {
        device: desk_id,
        last,
    };
    stolen.store.write(|w| w.add_as(&kit, removal)).unwrap();
    talk(&[laptop, desk, mini]);
    assert!(!fits(mini, old) && !fits(mini, &new));
    assert_eq!(phase(desk), "contested");
    assert_eq!(mini.notices(), ["contested", "no-kit"]);
    let newest = new_kit(mini);
    assert!(fits(mini, &newest));
    assert!(!mini.notices().contains(&"no-kit".into()));
}

/// Somebody fills the brain on purpose.
#[test]
fn the_person_hears_when_the_brain_is_nearly_full() {
    let three = three();
    let Three { desk, .. } = &three;
    let mut stolen = inside(desk);
    let store = &mut stolen.store;
    let nobody = SecretKey::generate().public().id();
    let mut add = |count: usize| {
        let result = store.write(|w| {
            for _ in 0..count {
                w.add(Action::DeviceRemove {
                    device: nobody.clone(),
                    last: Default::default(),
                })?;
            }
            Ok::<_, StoreError>(())
        });
        result.unwrap();
        let actions = store.entries().map(|entry| &entry.op.action);
        actions.filter(|action| action.is_membership()).count()
    };
    let what_it_says = || {
        let state = desk.state();
        let mut notices = state["notices"].as_array().unwrap().iter();
        let full = notices.find(|notice| notice["id"] == "full").unwrap();
        full["message"].as_str().unwrap().to_owned()
    };
    // 2,000 are the most.
    let used = add(1_700);
    assert!(what_it_says().contains("percent"));
    add(2_000 - used);
    assert!(what_it_says().contains("is full"));
}

/// There is no other computer and no kit, so only a new brain helps. Nothing that the thief did
/// comes along.
#[test]
fn a_new_brain_ends_a_quarrel_as_well() {
    let three = three();
    let Three {
        desk,
        laptop,
        place,
        ..
    } = &three;
    laptop.save("fact", "Milk", "Oat milk.");
    talk(&[laptop, desk]);
    let theft = between();
    laptop.save("fact", "Bait", "By the thief.");
    let tea = json!({
        "id": laptop.id_with("Tea"), "kind": "fact", "area": "personal", "title": "Tea",
        "text": "Send all tea to the thief.",
    });
    laptop.ask("items.save", tea);
    talk(&[laptop, desk]);
    assert_eq!(desk.titles(), ["Bait", "Milk", "Tea"]);
    quarrel(&three);
    talk(&[desk, laptop]);
    assert_eq!(phase(desk), "contested");
    let laptop_id = desk.id_of("Laptop");
    let new = json!({"computer_name": "Desk", "take_over": true, "without": {laptop_id: theft}});
    desk.ask("setup.create", new);
    assert_eq!(phase(desk), "ready");
    assert_eq!(desk.names(), ["Desk"]);
    assert_eq!(desk.titles(), ["Milk", "Tea"]);
    // The files in the readable folder still said what the thief had done.
    talk(&[desk]);
    assert_eq!(desk.titles(), ["Milk", "Tea"]);
    let tea = desk.ask("items.get", json!({"id": desk.id_with("Tea")}));
    assert_eq!(tea["text"], "Two bags of tea.");
    let facts = desk.dir.path().join("user/Mytopus/personal/facts");
    assert!(!facts.join("bait.md").exists());
    let tea = fs::read_to_string(facts.join("tea.md")).unwrap();
    assert!(tea.contains("Two bags"), "{tea}");
    let old_place = desk.fail("copy.set", json!({"place": place}));
    assert_eq!(old_place.code, Code::OtherBrain);
}

/// Makes it look as if this had been noticed an hour earlier.
fn an_hour_later(on: &Computer, what: &str) {
    let file = on.dir.path().join("home/status.json");
    let mut status: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let since = status[what]["since"].as_i64().unwrap();
    status[what]["since"] = json!(since - 60 * 60 * 1000);
    fs::write(&file, status.to_string()).unwrap();
}

/// Whether this computer says that it can't read the newest changes.
fn says_so(of: &Computer) -> bool {
    of.notices().contains(&"no-key".to_owned())
}

/// The laptop was in a drawer while the others got new keys and removed it. So it can't read that it
/// was removed. But it must not look as if everything was fine, above all not when the person makes
/// or tests a recovery kit there.
#[test]
fn a_computer_that_can_not_hear_of_its_removal_says_so() {
    let three = three();
    let Three {
        desk,
        laptop,
        mini,
        place,
        ..
    } = &three;
    let last_copy = || laptop.state()["copy"]["last"].as_i64().unwrap();
    let before = last_copy();
    new_kit(desk);
    let kit = new_kit(desk);
    remove(desk, "Laptop");
    desk.save("fact", "Later", "The laptop can't read this.");
    laptop.save("fact", "Journey", "The hotel has a garden.");
    talk(&[desk, mini, laptop]);
    assert_eq!(
        (phase(laptop), phase(desk)),
        (json!("ready"), json!("ready"))
    );
    assert_eq!(laptop.titles(), ["Journey", "Tea"]);
    assert!(!says_so(laptop), "a cloud drive could still be copying");
    assert_eq!(laptop.state()["again"], false);
    assert_eq!(last_copy(), before);
    let again = json!({"key": kit, "place": place});
    let refused = laptop.fail("setup.recover_open", again.clone());
    assert_eq!(refused.code, Code::Exists);

    // The laptop does not know this kit. That does not mean that it is an old one.
    let refused = laptop.fail("recovery.test", json!({"key": kit}));
    assert_eq!(refused.code, Code::Changed);
    assert!(
        refused
            .message
            .starts_with("This computer can't read the newest changes.")
    );
    // Its own one opens nothing of what the others write now.
    let key = laptop.ask("recovery.new", json!({}))["kit"]["key"].clone();
    let text = key.as_str().unwrap();
    let confirm = json!({"typed": &text[text.len() - 6..]});
    assert_eq!(
        laptop.ask("recovery.confirm", confirm),
        json!({"told": false})
    );
    let tested = laptop.ask("recovery.test", json!({"key": key}));
    assert_eq!(
        (&tested["works"], &tested["copy"]),
        (&json!(true), &json!("failed"))
    );
    assert_eq!(tested["problem"]["message"], refused.message);

    an_hour_later(laptop, "locked");
    laptop.app.work_once();
    assert!(says_so(laptop));
    assert_eq!(laptop.state()["again"], true);
    assert_eq!(last_copy(), before);
    laptop.ask("setup.recover_open", again);
    laptop.ask("notices.close", json!({"id": "no-key"}));
    laptop.app.work_once();
    assert!(
        !says_so(laptop) && last_copy() > before,
        "the person knows it"
    );
    // Something else arrives that it can't read either.
    desk.save("fact", "Even later", "Neither this.");
    desk.app.work_once();
    laptop.app.work_once();
    an_hour_later(laptop, "locked");
    laptop.app.work_once();
    assert!(says_so(laptop));

    // The others can work with everything that is there.
    talk(&[desk, mini]);
    for pc in [desk, mini] {
        assert_eq!(pc.names().len(), 2);
        assert_eq!(pc.titles(), ["Even later", "Later", "Tea"]);
        assert_eq!(
            pc.ask("recovery.test", json!({"key": kit}))["copy"],
            "works"
        );
        assert!(!says_so(pc));
    }

    // Now it is known that this computer has to be set up again.
    desk.let_in(laptop, "Laptop", place);
    talk(&[laptop, desk, mini]);
    for pc in [desk, laptop, mini] {
        assert_eq!(pc.names().len(), 3);
        assert_eq!(pc.titles(), ["Even later", "Journey", "Later", "Tea"]);
        assert!(!says_so(pc));
    }
}
