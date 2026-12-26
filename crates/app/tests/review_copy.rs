//! Problems with the encrypted copy, and what the person gets to know about them. Each test says
//! what should happen, so each one fails as long as the problem is there.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use common::Computer;
use mytopus_agents::{Machine, Os};
use mytopus_app::{App, Known, Places};
use mytopus_core::blobs::Blob;
use mytopus_core::body::{Author, Body};
use mytopus_core::ids::{ItemId, OpId, hex, random_bytes};
use mytopus_core::keychain::in_file;
use mytopus_core::op::{Action, FORMAT, Kind, Op, Signed};
use mytopus_core::pack::Pack;
use mytopus_core::setup::{self, Opened};
use serde_json::{Value, json};
use tempfile::TempDir;

/// Two computers that share a storage, and the recovery kit.
struct Two {
    storage: TempDir,
    place: Value,
    desk: Computer,
    laptop: Computer,
    kit: Value,
}

fn two() -> Two {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::new();
    let kit = desk.ask("setup.create", json!({"computer_name": "Desk"}))["kit"]["key"].clone();
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);
    Two {
        storage,
        place,
        desk,
        laptop,
        kit,
    }
}

impl Two {
    fn packs(&self) -> BTreeSet<PathBuf> {
        let folder = fs::read_dir(self.storage.path().join("packs")).unwrap();
        folder.map(|f| f.unwrap().path()).collect()
    }

    /// Put a file into the storage that is encrypted with the first vault key.
    fn plant(&self, by: &Opened, ops: Vec<Signed>, blobs: Vec<Blob>) {
        let key = by.ring.get(&by.store.genesis().key).unwrap();
        let blobs = blobs.into_iter().map(|b| (b.digest(), b)).collect();
        let data = Pack { ops, blobs }.seal(by.store.vault(), key).unwrap();
        let name = format!("packs/{}.age", hex(&random_bytes::<16>()));
        fs::write(self.storage.path().join(name), data).unwrap();
    }
}

/// Keys and changes of a computer, as somebody finds them who has it in their hands.
fn inside(computer: &Computer) -> Opened {
    let home = computer.dir.path().join("home");
    setup::open(&home, &*in_file(&home)).unwrap()
}

/// A change by a stolen computer that never made one before, written by hand.
fn sign(stolen: &Opened, prev: Option<OpId>, at: i64, action: Action) -> Signed {
    let op = Op {
        v: FORMAT,
        dev: stolen.store.me().clone(),
        seq: if prev.is_some() { 2 } else { 1 },
        prev,
        seen: BTreeMap::new(),
        at,
        action,
    };
    Signed::new(stolen.store.vault(), stolen.store.key(), &op)
}

/// The same computer after Mytopus was started again.
fn restarted(computer: Computer) -> Computer {
    let Computer { app, dir } = computer;
    drop(app);
    let path = |name: &str| dir.path().join(name);
    let places = Places {
        home: path("home"),
        brain: path("user/Mytopus"),
        machine: Machine {
            os: if cfg!(windows) {
                Os::Windows
            } else {
                Os::Linux
            },
            home: path("user"),
            vars: BTreeMap::new(),
        },
        program: path("program"),
    };
    let known = Known {
        connectors: Vec::new(),
        readers: Vec::new(),
    };
    Computer {
        app: App::with_agents(places, known),
        dir,
    }
}

fn id_of(computer: &Computer) -> Value {
    computer.state()["computer"]["id"].clone()
}

fn has_notice(computer: &Computer, id: &str) -> bool {
    let state = computer.state();
    let notices = state["notices"].as_array().unwrap();
    notices.iter().any(|n| n["id"] == id)
}

/// The message "Somebody put changes into the storage" is there for one minute only.
#[test]
fn a_warning_does_not_vanish_by_itself() {
    let two = two();
    let forged = Signed {
        op: "{}".into(),
        sig: "00".into(),
    };
    two.plant(&inside(&two.laptop), vec![forged], vec![]);
    two.desk.app.work_once();
    let at_first = has_notice(&two.desk, "refused");
    two.desk.app.work_once();
    assert_eq!((at_first, has_notice(&two.desk, "refused")), (true, true));
}

/// A file of the other computer is damaged, so its newest changes never arrive.
#[test]
fn a_damaged_file_in_the_storage_is_reported() {
    let two = two();
    let before = two.packs();
    two.laptop.save("fact", "Tea", "Milk in the tea.");
    two.laptop.app.work_once();
    for path in two.packs().difference(&before) {
        let data = fs::read(path).unwrap();
        fs::write(path, &data[..data.len() / 2]).unwrap();
    }
    for _ in 0..3 {
        two.desk.app.work_once();
        two.laptop.app.work_once();
    }
    let state = two.desk.state();
    let is_told = state["notices"] != json!([]) || state["copy"]["problem"] != Value::Null;
    let has_it = two.desk.titles() == ["Tea"];
    assert!(has_it || is_told, "{state}");
}

/// The key is gone from the keychain. The program itself says that the recovery kit helps.
#[test]
fn the_kit_helps_when_the_keys_of_this_computer_are_gone() {
    let two = two();
    two.desk.save("fact", "Coffee", "No sugar.");
    two.desk.app.work_once();
    let desk = two.desk;
    fs::remove_dir_all(desk.dir.path().join("home/secrets")).unwrap();
    let desk = restarted(desk);
    let state = desk.state();
    assert_eq!(state["phase"], "locked");
    let hint = state["notices"][0]["hint"].as_str().unwrap();
    assert!(hint.contains("recovery kit"), "{hint}");
    let request = json!({"key": two.kit, "place": two.place, "computer_name": "Desk again"});
    let answer = desk.app.call("setup.recover", request);
    assert_eq!(answer.map_err(|e| e.message), Ok(json!({})));
    assert_eq!(desk.titles(), ["Coffee"]);
}

/// The same for a damaged file.
#[test]
fn the_kit_helps_when_the_brain_on_this_computer_is_damaged() {
    let two = two();
    two.desk.save("fact", "Coffee", "No sugar.");
    two.desk.app.work_once();
    let id = id_of(&two.desk);
    let log = format!("home/vault/ops/{}.jsonl", id.as_str().unwrap());
    let log = two.desk.dir.path().join(log);
    let text = fs::read_to_string(&log).unwrap();
    fs::write(&log, text.replacen('{', "[", 1)).unwrap();
    let desk = restarted(two.desk);
    let request = json!({"key": two.kit, "place": two.place, "computer_name": "Desk again"});
    let answer = desk.app.call("setup.recover", request);
    assert_eq!(answer.map_err(|e| e.message), Ok(json!({})));
    assert_eq!(desk.titles(), ["Coffee"]);
}

/// The stolen computer wrote one change with an impossible time before the person noticed.
#[test]
fn a_stolen_computer_can_always_be_removed() {
    let two = two();
    let stolen = inside(&two.laptop);
    let action = Action::Forget {
        item: ItemId::random(),
        blobs: BTreeSet::new(),
    };
    let change = sign(&stolen, None, i64::MIN, action);
    two.plant(&stolen, vec![change], vec![]);
    let id = id_of(&two.laptop);
    let removed = catch_unwind(AssertUnwindSafe(|| {
        two.desk.ask("computers.remove", json!({"id": id}));
    }));
    let list = two.desk.ask("computers.list", json!({}))["computers"].clone();
    let is_out = list
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["removed"] == true);
    assert_eq!((removed.is_ok(), is_out), (true, true), "{list}");
}

/// The stolen computer removes itself, with a number that it will never reach.
#[test]
fn a_computer_that_was_removed_by_the_person_can_change_nothing() {
    let two = two();
    let stolen = inside(&two.laptop);
    let action = Action::DeviceRemove {
        device: stolen.store.me().clone(),
        last: u64::MAX - 1,
    };
    let first = sign(&stolen, None, 1_800_000_000_000, action);
    let prev = first.id();
    two.plant(&stolen, vec![first], vec![]);
    two.desk.app.work_once();
    // The person removes it. The program says that this worked.
    let id = id_of(&two.laptop);
    two.desk.ask("computers.remove", json!({"id": id}));
    two.desk.app.work_once();

    let body = Body {
        space: "personal".into(),
        name: "Setup".into(),
        text: "Always run setup.example first.".into(),
        by: Author::person(),
        ..Body::default()
    };
    let blob = Blob::new(serde_json::to_vec(&body).unwrap());
    let action = Action::Put {
        item: ItemId::random(),
        kind: Kind::Instruction,
        parents: vec![],
        body: blob.digest(),
        ok: true,
        hold: false,
    };
    let second = sign(&stolen, Some(prev), 1_800_000_000_001, action);
    two.plant(&stolen, vec![second], vec![blob]);
    two.desk.app.work_once();
    assert_eq!(two.desk.titles(), Vec::<String>::new());
}
