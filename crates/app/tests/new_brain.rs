//! The brain can't be made safe again, for example because somebody with a stolen computer has shut
//! out all the others. So this computer begins a new one, and nothing of the memory is lost.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{AGENT, Computer};
use mytopus_app::Code;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Every file below a folder, with what is in it.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(next) = dirs.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().display().to_string();
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn take_over(pc: &Computer) -> Value {
    let request = json!({"computer_name": "Desk", "take_over": true});
    pc.ask("setup.create", request)["kit"]["key"].clone()
}

/// What a person sees of their memory, without what belongs to this one brain.
fn memory(pc: &Computer) -> Value {
    let list = |method: &str, params: Value| pc.ask(method, params);
    let mut items = list("items.list", json!({"limit": 100}));
    for item in items["items"].as_array_mut().unwrap() {
        let one = pc.ask("items.get", json!({"id": item["id"]}));
        // The time can be some milliseconds later.
        item["at"] = json!(item["at"].as_i64().unwrap() / 10_000);
        item["text"] = one["text"].clone();
        item["versions"] = json!(one["versions"].as_array().unwrap().len());
        item.as_object_mut().unwrap().remove("version");
    }
    let mut waiting = list("waiting.list", json!({}))["items"].clone();
    for item in waiting.as_array_mut().unwrap() {
        *item = json!([item["id"], item["title"]]);
    }
    let mut chats = list("chats.list", json!({}))["chats"].clone();
    for chat in chats.as_array_mut().unwrap() {
        let messages = pc.ask("chats.get", json!({"id": chat["id"]}))["messages"].clone();
        *chat = json!([chat["title"], chat["area"], messages]);
    }
    json!({
        "items": items,
        "waiting": waiting,
        "areas": list("areas.list", json!({})),
        "chats": chats,
    })
}

/// A computer that is used by a person and an agent. Returns also its recovery key.
fn desk(storage: &TempDir) -> (Computer, Value) {
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}));
    desk.ask("copy.set", json!({"place": Computer::place(storage)}));
    let folder = desk.dir.path().join("user/code");
    fs::create_dir_all(&folder).unwrap();
    let work = json!({"title": "Work", "folders": [folder], "agents": [AGENT], "chats": "full"});
    desk.ask("areas.save", work);
    desk.connect(&Computer::all_options());

    let coffee = desk.save("fact", "Coffee", "No sugar in the coffee.");
    let change = json!({
        "id": coffee, "kind": "fact", "area": "personal", "title": "Coffee", "text": "Black.",
    });
    desk.ask("items.save", change);
    desk.save("instruction", "Short", "Answer in short sentences.");
    desk.save("skill", "baking", "# How to bake bread");
    let folder = folder.display();
    desk.write_testy(
        "chats/one.txt",
        &format!("{folder}\nHow hot?\n250 degrees."),
    );
    for _ in 0..2 {
        desk.app.work_once();
    }
    desk.ask("chats.bring_in", json!({}));
    let agent = desk.app.session(AGENT, Some("two"), None);
    let rule = json!({"kind": "rule", "title": "Loud", "text": "Always shout."});
    agent.call("propose", rule).unwrap();
    desk.app.work_once();
    (desk, kit["kit"]["key"].clone())
}

#[test]
fn a_new_brain_goes_on_with_everything() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, old_key) = desk(&storage);
    let before = memory(&desk);
    assert_eq!(before["chats"].as_array().unwrap().len(), 1, "{before:#}");
    assert_eq!(before["waiting"].as_array().unwrap().len(), 1);
    let user = desk.dir.path().join("user");
    let user_files = files(&user);
    // Only if the person wants it.
    let create = json!({"computer_name": "Desk"});
    assert_eq!(desk.fail("setup.create", create).code, Code::Exists);

    let key = take_over(&desk);
    assert_ne!(key, old_key);
    let state = desk.state();
    let shown = (&state["phase"], &state["kit_saved"], &state["copy"]["on"]);
    assert_eq!(shown, (&json!("ready"), &json!(false), &json!(false)));
    assert_eq!(desk.names(), ["Desk"]);
    assert_eq!(memory(&desk), before);
    // Neither the readable folder nor the files of the agent change.
    for _ in 0..2 {
        desk.app.work_once();
    }
    assert_eq!(files(&user), user_files);
    assert_eq!(memory(&desk), before);
    let agents = desk.ask("agents.list", json!({}))["agents"].clone();
    assert_eq!(agents[0]["connected"], json!(true));

    // Where the copy of the old brain is, there is no place for the new one.
    let old_place = json!({"place": Computer::place(&storage)});
    assert_eq!(desk.fail("copy.set", old_place).code, Code::OtherBrain);
    let new_storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&new_storage);
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let open = json!({"key": old_key, "place": place});
    assert_eq!(
        Computer::new().fail("setup.recover_open", open).code,
        Code::Wrong
    );
    let laptop = desk.invite("Laptop", &place);
    laptop.app.work_once();
    assert_eq!(laptop.titles(), desk.titles());
    let new = Computer::new();
    assert_eq!(
        new.recover("New", &key, &place, &["Desk"]),
        ["Desk", "Laptop"]
    );
    assert_eq!(new.titles(), desk.titles());
}

/// Somebody has shut out this computer. The person sees everything that was there until then.
#[test]
fn a_removed_computer_goes_on_with_its_own_brain() {
    let storage = tempfile::tempdir().unwrap();
    let (desk, _) = desk(&storage);
    let laptop = desk.invite("Laptop", &Computer::place(&storage));
    laptop.app.work_once();
    let before = memory(&laptop);
    let list = desk.ask("computers.list", json!({}))["computers"].clone();
    let list = list.as_array().unwrap();
    let id = list.iter().find(|c| c["name"] == json!("Laptop")).unwrap()["id"].clone();
    desk.ask("computers.remove", json!({"id": id}));
    desk.save("fact", "Later", "The laptop must not hear of this.");
    desk.app.work_once();
    laptop.app.work_once();
    assert_eq!(laptop.state()["phase"], "removed");

    take_over(&laptop);
    assert_eq!(laptop.state()["phase"], "ready");
    assert_eq!(laptop.names(), ["Desk"]);
    let after = memory(&laptop);
    assert_eq!(after["items"], before["items"]);
    assert_eq!(after["waiting"], before["waiting"]);
    assert_eq!(after["chats"], before["chats"]);
    assert_eq!(
        laptop
            .save("fact", "New", "It is a brain like any other.")
            .len(),
        24
    );
}

/// If the old brain can't be read, there is nothing to take over, and all of it stays as it was.
#[test]
fn a_brain_that_can_not_be_read_stays_as_it_is() {
    let storage = tempfile::tempdir().unwrap();
    let (mut desk, _) = desk(&storage);
    let home = desk.dir.path().join("home");
    let file = home.join("vault/genesis.json");
    let whole = fs::read(&file).unwrap();
    let before = memory(&desk);
    fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    desk.restart();
    assert_eq!(desk.state()["phase"], "damaged");
    let request = json!({"computer_name": "Desk", "take_over": true});
    desk.fail("setup.create", request.clone());
    fs::write(&file, &whole).unwrap();
    desk.restart();
    assert_eq!(memory(&desk), before);
    let names = files(&home).into_keys();
    let left: Vec<String> = names
        .filter(|name| name.starts_with("old-") || name.starts_with("setting-up"))
        .collect();
    assert_eq!(left, [""; 0]);

    // There is nothing yet on a new computer.
    let new = Computer::new();
    new.fail("setup.create", request);
    assert_eq!(new.state()["phase"], "new");
}
