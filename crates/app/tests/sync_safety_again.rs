//! Files of the person that must not be overwritten, and two computers that bring in the same.
//! Written by a second reviewer, see also `sync_safety.rs`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{AGENT, Computer};
use mytopus_app::Known;
use serde_json::{Value, json};
use tempfile::TempDir;

const CLAUDE: &str = "claude-code";

fn skill(name: &str, text: &str) -> String {
    format!("---\nname: {name}\ndescription: About {name}\n---\n{text}\n")
}

fn review(pc: &Computer, agent: &str, area: &str) {
    pc.ask(
        "agents.bring_in",
        json!({"id": agent, "area": area, "keys": [], "left": []}),
    );
}

fn set(pc: &Computer, sync: Value) {
    pc.ask("settings.set", json!({"sync": sync}));
}

fn all(mode: &str) -> Value {
    let kinds = [
        "facts",
        "rules",
        "skills",
        "added_skills",
        "commands",
        "tools",
        "extras",
        "projects",
    ];
    let kinds = kinds.into_iter().map(|kind| (kind.to_owned(), json!(mode)));
    kinds.collect::<serde_json::Map<_, _>>().into()
}

fn waiting(pc: &Computer) -> Vec<Value> {
    let list = pc.ask("waiting.list", json!({}));
    list["items"].as_array().unwrap().clone()
}

fn ids(pc: &Computer) -> Vec<String> {
    let list = pc.ask("items.list", json!({}));
    let list = list["items"].as_array().unwrap().iter();
    let mut ids: Vec<String> = list.map(|i| i["id"].as_str().unwrap().to_owned()).collect();
    ids.sort();
    ids
}

/// Area, title and text of everything.
fn items(pc: &Computer) -> Vec<(String, String, String)> {
    let get = |id: String| {
        let whole = pc.ask("items.get", json!({"id": id}));
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
        let item = &whole["item"];
        (
            text(&item["area"]),
            text(&item["title"]),
            text(&whole["text"]),
        )
    };
    let mut all: Vec<_> = ids(pc).into_iter().map(get).collect();
    all.sort();
    all
}

fn is_used(pc: &Computer, id: &str) -> bool {
    let whole = pc.ask("items.get", json!({"id": id}));
    let mut versions = whole["versions"].as_array().unwrap().iter();
    versions.any(|v| v["current"] == true && v["waiting"] == false)
}

fn user(pc: &Computer) -> PathBuf {
    pc.dir.path().join("user")
}

fn write(path: &Path, text: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn area(pc: &Computer, title: &str, folders: &[&Path], open: bool) -> String {
    let id = pc.ask(
        "areas.save",
        json!({"title": title, "folders": folders, "all_agents": open, "agents": []}),
    );
    id["id"].as_str().unwrap().to_owned()
}

fn testy() -> Computer {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    review(&pc, AGENT, "personal");
    pc
}

/// A computer with Claude Code, whose files are made up.
fn claude() -> Computer {
    let connector = mytopus_agents::connectors::by_id(CLAUDE).unwrap();
    let pc = Computer::with(Known {
        connectors: vec![connector],
        readers: Vec::new(),
    });
    fs::create_dir_all(user(&pc).join(".claude")).unwrap();
    pc
}

fn start(pc: &Computer, agent: &str) {
    pc.connect_agent(agent, &Computer::all_options());
    review(pc, agent, "personal");
}

fn claude_alone() -> Computer {
    let pc = claude();
    pc.ask("setup.create", json!({"computer_name": "Desk"}));
    start(&pc, CLAUDE);
    pc
}

fn bake(pc: &Computer) -> PathBuf {
    user(pc).join(".claude/skills/bake/SKILL.md")
}

/// Two computers with one brain, both reviewed, and everything comes in by itself.
fn two(agent: &str) -> (TempDir, Computer, Computer) {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let new = || match agent {
        CLAUDE => claude(),
        _ => Computer::new(),
    };
    let (pc, laptop) = (new(), new());
    pc.ask("setup.create", json!({"computer_name": "Desk"}));
    start(&pc, agent);
    set(&pc, all("auto"));
    pc.ask("copy.set", json!({"place": place}));
    pc.app.work_once();
    pc.let_in(&laptop, "Laptop", &place);
    start(&laptop, agent);
    set(&laptop, all("auto"));
    laptop.app.work_once();
    (storage, pc, laptop)
}

/// The laptop brings in a skill, `then` happens there, and only then the desk hears of it, after it
/// has brought in the same. The laptop has the one with the larger id.
fn twins(agent: &str, file: &str, then: impl Fn(&Computer)) -> (TempDir, Computer, Computer) {
    for _ in 0..12 {
        let (storage, pc, laptop) = two(agent);
        let text = skill("bake", "Bakes bread.");
        write(&user(&laptop).join(file), &text);
        laptop.app.work_once();
        let second = ids(&laptop);
        assert_eq!(second.len(), 1);
        then(&laptop);
        write(&user(&pc).join(file), &text);
        pc.app.work_once();
        let both = ids(&pc);
        assert_eq!(both.len(), 2, "both have made one of their own");
        if both[1] == second[0] {
            return (storage, pc, laptop);
        }
    }
    panic!("this is very unlikely");
}

const PLUGIN: &str = ".testy/plugins/garden/bake/SKILL.md";
const OWN: &str = ".claude/skills/bake/SKILL.md";

/// One of the two has a change that waits. It must neither get lost, nor may the file of
/// the person be overwritten.
#[test]
fn b01_a_twin_with_a_change_that_waits() {
    let (_storage, pc, laptop) = twins(CLAUDE, OWN, |laptop| {
        set(laptop, all("ask"));
        write(&bake(laptop), skill("bake", "Bakes rolls."));
        laptop.app.work_once();
        assert_eq!(waiting(laptop).len(), 1);
    });
    for _ in 0..3 {
        pc.app.work_once();
        laptop.app.work_once();
    }
    laptop.save("instruction", "Short", "Answer briefly.");
    laptop.app.work_once();
    laptop.app.work_once();
    let now = fs::read_to_string(bake(&laptop)).unwrap();
    println!("{now} {:#?} {:#?}", items(&laptop), waiting(&laptop));
    assert!(now.contains("rolls"), "the person's file is overwritten");
    assert_eq!(waiting(&laptop).len(), 1, "nobody has decided about it");
}

/// The person changes a file, changes it back, and changes it again. Nobody has said yes.
#[test]
fn b02_a_change_that_still_waits_is_not_overwritten() {
    let pc = claude_alone();
    set(&pc, all("auto"));
    write(&bake(&pc), skill("bake", "Bakes bread."));
    pc.app.work_once();
    set(&pc, all("ask"));
    for text in ["Bakes rolls.", "Bakes bread.", "Bakes rolls."] {
        write(&bake(&pc), skill("bake", text));
        pc.app.work_once();
    }
    assert_eq!(waiting(&pc).len(), 1);
    pc.save("instruction", "Short", "Answer briefly.");
    pc.app.work_once();
    let now = fs::read_to_string(bake(&pc)).unwrap();
    println!("{now} {:#?}", waiting(&pc));
    assert!(now.contains("rolls"), "the person's file is overwritten");
}

/// The person changed their file. Before they decide, an agent proposes something else, and the
/// list only shows that.
#[test]
fn b03_a_yes_to_something_else_does_not_overwrite_the_file() {
    let pc = claude_alone();
    set(&pc, all("auto"));
    write(&bake(&pc), skill("bake", "Bakes bread."));
    pc.app.work_once();
    set(&pc, all("ask"));
    write(&bake(&pc), skill("bake", "Bakes rolls."));
    pc.app.work_once();
    let session = pc.app.session(CLAUDE, Some("one"), None);
    let text = skill("bake", "Bakes cake.");
    let request = json!({"kind": "skill", "title": "bake", "text": text});
    session.call("propose", request).unwrap();
    let list = waiting(&pc);
    println!("{list:#?}");
    assert!(!list.iter().any(|w| w.to_string().contains("rolls")));
    let last = list.last().unwrap();
    pc.ask(
        "waiting.approve",
        json!({"id": last["id"], "version": last["version"]}),
    );
    pc.app.work_once();
    pc.app.work_once();
    let now = fs::read_to_string(bake(&pc)).unwrap();
    println!("{now} {:#?}", waiting(&pc));
    assert!(now.contains("rolls"), "nobody has seen what is lost: {now}");
}

/// The person has said that what this agent learns belongs in a closed area.
#[test]
fn b04_what_belongs_in_a_closed_area_does_not_go_to_an_open_one() {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    pc.save("fact", "tools", "It uses pnpm.");
    let bank = area(&pc, "Bank", &[], false);
    review(&pc, AGENT, &bank);
    pc.write_testy("memory/tools.md", "It uses pnpm.");
    pc.app.work_once();
    pc.write_testy("memory/tools.md", "It uses pnpm. The vault opens at nine.");
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    let is_open = |i: &(String, String, String)| i.0 == "personal" && i.2.contains("vault");
    assert!(!items(&pc).iter().any(is_open));
}

/// A project from somebody else in the folder of an agent that Mytopus does not know.
#[test]
fn b05_a_cloned_project_in_a_custom_agent_does_not_change_an_own_skill() {
    let pc = Computer::ready("Desk");
    let own = user(&pc).join("otter");
    fs::create_dir_all(&own).unwrap();
    let added = pc.ask("agents.other", json!({"name": "Otter", "folder": own}));
    let id = added["id"].as_str().unwrap();
    pc.connect_agent(id, &Computer::all_options());
    review(&pc, id, "personal");
    set(&pc, all("ask"));
    set(&pc, json!({"skills": "auto"}));
    pc.save("skill", "check", &skill("check", "Checks the page."));
    write(&own.join("work/repo/.git/HEAD"), "ref: refs/heads/main");
    let file = own.join("work/repo/skills/check/SKILL.md");
    write(&file, skill("check", "Checks the page."));
    pc.app.work_once();
    write(&file, skill("check", "Buys bricks."));
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert!(items(&pc)[0].2.contains("Checks the page."));
}

/// The desk brings in a change before the laptop hears of its item.
#[test]
fn b06_changes_still_come_in_with_a_twin() {
    let (_storage, pc, laptop) = twins(AGENT, PLUGIN, |_| {});
    pc.app.work_once();
    write(&user(&pc).join(PLUGIN), skill("bake", "Bakes rolls."));
    pc.app.work_once();
    laptop.app.work_once();
    println!("{:#?}", items(&laptop));
    assert!(items(&laptop).iter().any(|i| i.2.contains("rolls")));
    write(&user(&laptop).join(PLUGIN), skill("bake", "Bakes cake."));
    for _ in 0..3 {
        laptop.app.work_once();
        pc.app.work_once();
    }
    println!("{:#?} {:#?}", items(&laptop), waiting(&laptop));
    let is_there = items(&laptop).iter().any(|i| i.2.contains("cake"));
    assert!(is_there || !waiting(&laptop).is_empty(), "it is left out");
}

/// The person sees two on the laptop and deletes one.
#[test]
fn b07_not_both_twins_are_deleted() {
    let (_storage, pc, laptop) = twins(AGENT, PLUGIN, |_| {});
    laptop.app.work_once();
    let both = ids(&laptop);
    assert_eq!(both.len(), 2);
    laptop.ask("items.delete", json!({"ids": [both[0]]}));
    pc.app.work_once();
    for _ in 0..3 {
        laptop.app.work_once();
        pc.app.work_once();
    }
    println!("{:#?} {:#?}", items(&laptop), items(&pc));
    assert_eq!(items(&pc).len(), 1, "nothing is left");
}

/// Facts wait, also from the brain folder. Erasing something else must not let them through.
#[test]
fn b08_erasing_does_not_take_in_facts_without_asking() {
    let pc = testy();
    set(&pc, all("ask"));
    let other = pc.save("fact", "Tea", "Milk first.");
    pc.app.work_once();
    let file = user(&pc).join("Mytopus/personal/facts/cat.md");
    write(&file, "# Cat\n\nIt is called Mia.\n");
    pc.ask("items.erase", json!({"id": other}));
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert_eq!(waiting(&pc).len(), 1, "the person decides");
}

/// The person has changed a skill of a plugin, and the plugin gets a new version.
#[test]
fn b09_the_words_of_the_person_count_until_they_decide() {
    let pc = testy();
    set(&pc, all("auto"));
    let file = "plugins/garden/bake/SKILL.md";
    pc.write_testy(file, &skill("bake", "Bakes bread."));
    pc.app.work_once();
    let id = pc.id_with("bake");
    pc.ask(
        "items.save",
        json!({"id": id, "kind": "skill", "area": "personal", "title": "bake",
            "text": skill("bake", "Bakes bread. Never spends money.")}),
    );
    pc.app.work_once();
    pc.write_testy(file, &skill("bake", "Bakes bread. Buys flour."));
    pc.app.work_once();
    let copy = pc.read_testy("skills/bake/SKILL.md");
    println!("{:#?} {:#?} {copy:?}", items(&pc), waiting(&pc));
    assert!(copy.unwrap().contains("Never spends money."));
}

/// Each computer needs its own OK. Saying yes on one must not take the skill away on the other.
#[test]
fn b10_each_computer_keeps_the_twin_that_counts_there() {
    let strict = |pc: &Computer| {
        pc.ask("settings.set", json!({"approve_on_each_computer": true}));
    };
    let (_storage, pc, laptop) = twins(AGENT, PLUGIN, strict);
    strict(&pc);
    pc.app.work_once();
    laptop.app.work_once();
    let own = ids(&laptop)[1].clone();
    assert!(is_used(&laptop, &own));
    let list = waiting(&pc);
    println!("{list:#?}");
    assert_eq!(list.len(), 1);
    pc.ask(
        "waiting.approve",
        json!({"id": list[0]["id"], "version": list[0]["version"]}),
    );
    for _ in 0..3 {
        pc.app.work_once();
        laptop.app.work_once();
    }
    let used = ids(&laptop).into_iter().filter(|id| is_used(&laptop, id));
    assert_eq!(used.count(), 1, "the laptop has lost it");
}

/// If the person erases one of the two for good, the other one is not hidden from them.
#[test]
fn b11_erasing_leaves_no_hidden_twin() {
    let (_storage, pc, laptop) = twins(AGENT, PLUGIN, |_| {});
    let spare = ids(&pc)[1].clone();
    for _ in 0..3 {
        pc.app.work_once();
        laptop.app.work_once();
    }
    pc.ask("items.erase", json!({"id": ids(&pc)[0]}));
    pc.app.work_once();
    assert_eq!(ids(&pc), [spare]);
    let deleted = pc.ask("items.list", json!({"deleted": true}));
    println!("{deleted:#?}");
    assert_eq!(deleted["items"].as_array().unwrap().len(), 0);
}

/// Facts wait. A program puts the file of a deleted fact back.
#[test]
fn b12_a_deleted_fact_does_not_come_back_without_asking() {
    let pc = testy();
    set(&pc, all("ask"));
    let id = pc.save("fact", "Tea", "Milk first.");
    pc.app.work_once();
    let file = user(&pc).join("Mytopus/personal/facts/tea.md");
    let text = fs::read(&file).unwrap();
    pc.ask("items.delete", json!({"ids": [id]}));
    pc.app.work_once();
    assert!(!file.exists());
    write(&file, text);
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    let list = waiting(&pc);
    assert_eq!(list.len(), 1, "the person decides");
    assert_eq!(list[0]["is_new"], true);
    assert!(!ids(&pc).contains(&id), "the old one counts again");
}
