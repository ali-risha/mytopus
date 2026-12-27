//! Damaged, huge and strange files, and mistakes in Mytopus itself, don't end the work in the
//! background. Found by a security review.

mod common;

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{Computer, Testy};
use mytopus_agents::{
    AgentError, Connector, Detected, Found, Limits, Machine, Plan, Record, Wanted,
};
use mytopus_app::Known;
use serde_json::json;

#[test]
fn strange_files_in_the_brain_folder_do_not_lock_the_person_out() {
    let computer = Computer::ready("Desk");
    computer.app.work_once();
    // An agent can make files there. No area has this name, so each of them is a problem to note.
    let area = computer
        .dir
        .path()
        .join("user/Mytopus/x".to_owned() + &"x".repeat(230));
    let mut folder = area.join("facts");
    // Longer paths are not possible on a Mac.
    let levels = if cfg!(target_os = "macos") { 2 } else { 9 };
    for _ in 0..levels {
        folder.push("y".repeat(230));
    }
    fs::create_dir_all(&folder).unwrap();
    for n in 0..8_000 {
        fs::write(folder.join(format!("{n}.md")), "").unwrap();
    }
    computer.app.work_once();
    let size = fs::metadata(computer.dir.path().join("home/status.json")).map_or(0, |m| m.len());
    let with_them = computer.app.call("state", json!({}));
    // The person finds them and deletes them.
    fs::remove_dir_all(&area).unwrap();
    computer.app.work_once();
    let without_them = computer.app.call("state", json!({}));
    assert!(
        with_them.is_ok() && without_them.is_ok(),
        "status.json had {size} bytes. With the files: {:?}. After they were deleted: {:?}",
        with_them.err(),
        without_them.err()
    );
}

#[test]
fn a_huge_status_file_does_not_stop_the_work_for_agents() {
    let computer = Computer::ready("Desk");
    computer.connect(&Computer::all_options());
    let ids = ["First rule", "Second rule"].map(|t| computer.save("instruction", t, t));
    let has = |title: &str| {
        let rules = computer.read_testy("RULES.md");
        rules.is_some_and(|text| text.contains(title))
    };
    computer.app.work_once();
    assert!(has("First rule") && has("Second rule"));
    computer.ask("items.delete", json!({"ids": [ids[0]]}));
    computer.app.work_once();
    assert!(!has("First rule") && has("Second rule"));

    // This file only says what went wrong lately. It gets as large as this in the test above.
    let status = computer.dir.path().join("home/status.json");
    fs::write(&status, " ".repeat((16 << 20) + 1)).unwrap();
    computer.ask("items.delete", json!({"ids": [ids[1]]}));
    computer.app.work_once();
    assert!(
        !has("Second rule"),
        "The person deleted this rule, but the agents still have it."
    );
}

#[test]
fn a_damaged_program_for_the_agents_is_repaired() {
    let computer = Computer::ready("Desk");
    computer.connect(&Computer::all_options());
    let name = if cfg!(windows) {
        "mytopus.exe"
    } else {
        "mytopus"
    };
    let program = computer.dir.path().join("home/bin").join(name);
    assert_eq!(fs::read_to_string(&program).unwrap(), "the program");
    // What a power cut leaves of a file that was copied without waiting for the disk.
    fs::write(&program, "").unwrap();
    computer.connect(&Computer::all_options());
    computer.app.work_once();
    assert_eq!(fs::read_to_string(&program).unwrap(), "the program");
}

/// The made-up agent, with a mistake in its connector that shows only once.
struct Shaky(Arc<AtomicBool>);

impl Connector for Shaky {
    fn id(&self) -> &'static str {
        Testy.id()
    }

    fn name(&self) -> &'static str {
        Connector::name(&Testy)
    }

    fn limits(&self) -> Limits {
        Testy.limits()
    }

    fn detect(&self, machine: &Machine) -> Detected {
        Testy.detect(machine)
    }

    fn plan(&self, machine: &Machine, wanted: &Wanted, last: &Record) -> Result<Plan, AgentError> {
        let is_broken = self.0.swap(false, Ordering::SeqCst);
        assert!(!is_broken, "a mistake in a connector");
        Testy.plan(machine, wanted, last)
    }

    fn plan_removal(&self, machine: &Machine, last: &Record) -> Result<Plan, AgentError> {
        Testy.plan_removal(machine, last)
    }

    fn find(&self, machine: &Machine, last: &Record) -> Result<Vec<Found>, AgentError> {
        Testy.find(machine, last)
    }
}

#[test]
fn one_mistake_does_not_end_the_work_in_the_background() {
    let is_broken = Arc::new(AtomicBool::new(false));
    let computer = Computer::with(Known {
        connectors: vec![Box::new(Shaky(is_broken.clone()))],
        readers: Vec::new(),
    });
    computer.ask("setup.create", json!({"computer_name": "Desk"}));
    computer.connect(&Computer::all_options());
    computer.app.start_working();
    let happens = |what: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(40);
        while !what() && Instant::now() < end {
            sleep(Duration::from_millis(200));
        }
        what()
    };
    let facts = computer.dir.path().join("user/Mytopus/personal/facts");
    computer.save("fact", "first", "One.");
    assert!(happens(&|| facts.join("first.md").exists()));

    is_broken.store(true, Ordering::SeqCst);
    computer.save("fact", "second", "Two.");
    assert!(happens(&|| !is_broken.load(Ordering::SeqCst)));
    computer.app.start_working();
    computer.save("fact", "third", "Three.");
    let goes_on = happens(&|| facts.join("third.md").exists());
    assert!(goes_on, "The work in the background has ended.");
    let notices = computer.state()["notices"].to_string();
    assert!(
        notices.contains("keeping your agents up to date"),
        "{notices}"
    );
    // It is tried again, and then the message goes away.
    assert!(happens(&|| {
        let notices = computer.state()["notices"].to_string();
        !notices.contains("keeping your agents up to date")
    }));
}

/// Real skills can have many folders inside each other. The history has the longest paths, because
/// the area and the name of the skill come in front.
#[test]
fn the_history_keeps_the_deepest_files_of_a_skill() {
    let pc = Computer::ready("Desk");
    let deepest = "a/b/c/d/e/f/g/h.txt";
    let long = format!("{}/x.txt", "y".repeat(190));
    pc.ask(
        "items.save",
        json!({"kind": "skill", "area": "personal", "title": "bake",
            "text": "---\nname: bake\ndescription: Bakes\n---\nBake.",
            "files": [{"path": deepest, "text": "deep"}, {"path": long, "text": "long"}]}),
    );
    pc.app.work_once();
    pc.app.work_once();
    let status = fs::read_to_string(pc.dir.path().join("home/status.json")).unwrap();
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert!(status["history_problem"].is_null(), "{status:#}");
    let deep = pc
        .dir
        .path()
        .join("user/Mytopus/personal/skills/bake")
        .join(deepest);
    assert_eq!(fs::read_to_string(deep).unwrap(), "deep");
}
