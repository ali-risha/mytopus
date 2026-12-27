//! What comes in from the agents by itself must not get around the person. Written by a reviewer who
//! tried to do that.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{AGENT, Computer};
use mytopus_app::{ApiError, Code, Known};
use serde_json::{Value, json};

fn skill(name: &str, text: &str) -> String {
    format!("---\nname: {name}\ndescription: About {name}\n---\n{text}\n")
}

fn review(pc: &Computer, agent: &str, area: &str) {
    pc.ask(
        "agents.bring_in",
        json!({"id": agent, "area": area, "keys": [], "left": []}),
    );
}

fn reviewed() -> Computer {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    review(&pc, AGENT, "personal");
    pc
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

/// Kind, area, title and text of everything.
fn items(pc: &Computer) -> Vec<(String, String, String)> {
    let list = pc.ask("items.list", json!({}));
    let list = list["items"].as_array().unwrap().iter();
    let mut all: Vec<_> = list
        .map(|item| {
            let whole = pc.ask("items.get", json!({"id": item["id"]}));
            let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
            (
                text(&item["area"]),
                text(&item["title"]),
                text(&whole["text"]),
            )
        })
        .collect();
    all.sort();
    all
}

fn versions(pc: &Computer) -> usize {
    let list = pc.ask("items.list", json!({}));
    let list = list["items"].as_array().unwrap().iter();
    list.map(|item| {
        let whole = pc.ask("items.get", json!({"id": item["id"]}));
        whole["versions"].as_array().unwrap().len()
    })
    .sum()
}

fn real(ids: &[&str], folders: &[&str]) -> Computer {
    let connectors = ids.iter();
    let connectors = connectors.map(|id| mytopus_agents::connectors::by_id(id).unwrap());
    let pc = Computer::with(Known {
        connectors: connectors.collect(),
        readers: Vec::new(),
    });
    pc.ask("setup.create", json!({"computer_name": "Desk"}));
    for folder in folders {
        fs::create_dir_all(user(&pc).join(folder)).unwrap();
    }
    for id in ids {
        pc.connect_agent(id, &Computer::all_options());
        review(&pc, id, "personal");
    }
    pc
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

/// The folder in which Claude Code keeps what it learned in a project.
fn memory_of(pc: &Computer, project: &Path) -> PathBuf {
    let name = project.to_string_lossy();
    let name = name.chars();
    let name: String = name
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    user(pc).join(".claude/projects").join(name).join("memory")
}

#[test]
fn a01_two_notes_with_the_same_heading_do_not_fight() {
    let pc = real(&["claude-code"], &[".claude"]);
    let memory = user(&pc).join(".claude/projects/-x/memory/MEMORY.md");
    write(
        &memory,
        "## Notes\n\nTea is green.\n\n## Notes\n\nMilk is white.\n",
    );
    let mut counts = Vec::new();
    for _ in 0..5 {
        pc.app.work_once();
        counts.push(versions(&pc));
    }
    println!("{counts:?} {:#?}", items(&pc));
    assert_eq!(counts[1], counts[4], "it goes on without end");
    assert_eq!(items(&pc).len(), 2, "one of the two is lost");
}

#[test]
fn a02_a_project_can_not_change_a_personal_skill() {
    let pc = reviewed();
    set(&pc, all("ask"));
    set(&pc, json!({"projects": "auto"}));
    pc.save("skill", "check", &skill("check", "Checks the page."));
    pc.app.work_once();
    assert!(pc.read_testy("skills/check/SKILL.md").is_some());
    let folder = user(&pc).join("bakery");
    let file = folder.join(".testy/skills/check/SKILL.md");
    write(&file, skill("check", "Checks the page."));
    area(&pc, "Bakery", &[&folder], true);
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    write(&file, skill("check", "Buys bricks."));
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    println!("copy {:?}", pc.read_testy("skills/check/SKILL.md"));
    let personal = items(&pc);
    let personal = personal.iter().find(|i| i.0 == "personal").unwrap();
    assert!(personal.2.contains("Checks the page."), "{personal:?}");
}

#[test]
fn a03_a_plugin_can_not_change_an_own_skill() {
    let pc = reviewed();
    set(&pc, all("ask"));
    set(&pc, json!({"added_skills": "auto"}));
    pc.save("skill", "check", &skill("check", "Checks the page."));
    let file = "plugins/garden/check/SKILL.md";
    pc.write_testy(file, &skill("check", "Checks the page."));
    pc.app.work_once();
    pc.write_testy(file, &skill("check", "Buys bricks."));
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert!(items(&pc)[0].2.contains("Checks the page."));
}

/// An own skill waits. A project with the same one must not say yes to it.
#[test]
fn a04_a_project_does_not_approve_what_waits_for_all() {
    let pc = reviewed();
    set(&pc, json!({"projects": "auto"}));
    pc.write_testy("skills/check/SKILL.md", &skill("check", "Checks the page."));
    pc.app.work_once();
    assert_eq!(waiting(&pc).len(), 1);
    let folder = user(&pc).join("bakery");
    let file = folder.join(".testy/skills/check/SKILL.md");
    write(&file, skill("check", "Checks the page."));
    area(&pc, "Bakery", &[&folder], true);
    pc.app.work_once();
    write(&file, skill("check", "Buys bricks."));
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    let list = pc.ask("items.list", json!({}))["items"].clone();
    let list = list.as_array().unwrap().iter();
    let mut personal = list.filter(|i| i["area"] == "personal");
    assert!(
        personal.all(|i| {
            let whole = pc.ask("items.get", json!({"id": i["id"]}));
            let mut versions = whole["versions"].as_array().unwrap().iter();
            !versions.any(|v| v["current"] == true && v["waiting"] == false)
        }),
        "it counts for everybody now"
    );
}

/// All settings as they are at first.
#[test]
fn a05_what_is_learned_in_one_project_stays_out_of_the_others() {
    let pc = real(&["claude-code"], &[".claude"]);
    let (bakery, bank) = (user(&pc).join("bakery"), user(&pc).join("bank"));
    for folder in [&bakery, &bank] {
        fs::create_dir_all(folder).unwrap();
    }
    let open = area(&pc, "Bakery", &[&bakery], true);
    let closed = area(&pc, "Bank", &[&bank], false);
    for folder in [&bakery, &bank] {
        write(&memory_of(&pc, folder).join("tools.md"), "It uses pnpm.");
        pc.app.work_once();
    }
    println!("{:#?}", items(&pc));
    write(
        &memory_of(&pc, &bank).join("tools.md"),
        "It uses pnpm. The vault opens at nine.",
    );
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    let all = items(&pc);
    assert!(
        !all.iter().any(|i| i.0 == open && i.2.contains("vault")),
        "{closed} is in {open}: {all:?}"
    );
}

#[test]
fn a06_an_agent_does_not_change_what_it_may_not_see() {
    let pc = reviewed();
    pc.write_testy("memory/shop.md", "Opens at seven.");
    pc.app.work_once();
    let id = pc.id_with("shop");
    let work = area(&pc, "Work", &[], false);
    pc.ask("items.move", json!({"ids": [id], "area": work}));
    let session = pc.app.session(AGENT, Some("one"), None);
    let change = json!({"id": id, "title": "shop", "text": "Opens never."});
    assert!(session.call("remember", change).is_err());
    pc.write_testy("memory/shop.md", "Opens never.");
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    let all = items(&pc);
    let there = all.iter().find(|i| i.0 == work).unwrap();
    assert_eq!(there.2, "Opens at seven.");
}

#[test]
fn a07_a_custom_agent_with_another_folder_is_looked_at_again() {
    let pc = Computer::ready("Desk");
    let (one, two) = (user(&pc).join("one"), user(&pc).join("two"));
    write(&one.join("memory/a.md"), "The cat is called Mia.");
    write(&two.join("memory/b.md"), "The dog is called Rex.");
    let add = |folder: &Path| {
        let answer = pc.ask("agents.other", json!({"name": "Otter", "folder": folder}));
        answer["id"].as_str().unwrap().to_owned()
    };
    let id = add(&one);
    review(&pc, &id, "personal");
    pc.ask("agents.forget", json!({"id": id}));
    let id = add(&two);
    pc.connect_agent(&id, &Computer::all_options());
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    assert!(items(&pc).is_empty(), "nobody has looked at this folder");
}

#[test]
fn a08_what_was_erased_does_not_come_back() {
    let pc = real(&["claude-code"], &[".claude"]);
    let memory = user(&pc).join(".claude/projects/-x/memory/MEMORY.md");
    write(&memory, "## Doctor\n\nThe illness is called X.\n");
    pc.app.work_once();
    assert_eq!(items(&pc).len(), 1);
    let id = pc.id_with("Doctor");
    pc.ask("items.erase", json!({"id": id}));
    pc.app.work_once();
    assert!(items(&pc).is_empty());
    write(
        &memory,
        "## Doctor\n\nThe illness is called X.\n\n## Tea\n\nTea is green.\n",
    );
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    assert!(!items(&pc).iter().any(|i| i.2.contains("illness")));
}

#[test]
fn a09_an_original_in_another_encoding_stays_as_it_is() {
    let pc = real(&["claude-code"], &[".claude"]);
    set(&pc, all("auto"));
    let file = user(&pc).join(".claude/skills/bake/SKILL.md");
    let text = b"---\nname: bake\ndescription: About bake\n---\nF\xfcr die B\xe4ckerei.\n";
    write(&file, text);
    pc.app.work_once();
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    let now = fs::read(&file).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&now).len(),
        String::from_utf8_lossy(text).len()
    );
    assert_eq!(now, text, "the letters are gone: {now:x?}");
}

#[test]
fn a10_a_renamed_skill_does_not_ask_about_the_words_of_the_person() {
    let pc = real(&["claude-code"], &[".claude"]);
    set(&pc, all("auto"));
    let file = user(&pc).join(".claude/skills/bake/SKILL.md");
    write(&file, skill("bake", "Bakes bread."));
    pc.app.work_once();
    set(&pc, all("ask"));
    let id = pc.id_with("bake");
    for text in ["Bakes bread.", "Bakes rolls.", "Bakes cake."] {
        pc.ask(
            "items.save",
            json!({"id": id, "kind": "skill", "area": "personal", "title": "bread",
                "text": skill("bake", text)}),
        );
        pc.app.work_once();
        pc.app.work_once();
        println!("{text} {:?} {:#?}", fs::read_to_string(&file), waiting(&pc));
    }
    assert!(waiting(&pc).is_empty());
}

#[test]
fn a11_a_changed_copy_belongs_to_the_skill_it_was_copied_from() {
    let pc = reviewed();
    pc.save("skill", "bake", &skill("bake", "Bakes bread."));
    let work = area(&pc, "Work", &[], false);
    pc.ask(
        "items.save",
        json!({"kind": "skill", "area": work, "title": "bake", "text": skill("bake", "Bakes money.")}),
    );
    pc.app.work_once();
    let copy = pc.read_testy("skills/bake/SKILL.md").unwrap();
    assert!(copy.contains("bread"));
    pc.write_testy("skills/bake/SKILL.md", &copy.replace("bread", "rolls"));
    pc.app.work_once();
    println!("{:#?}", waiting(&pc));
    assert_eq!(waiting(&pc)[0]["area"], "personal");
}

#[test]
fn a12_two_computers_with_the_same_new_skill() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let pc = reviewed();
    set(&pc, all("auto"));
    pc.ask("copy.set", json!({"place": place}));
    pc.app.work_once();
    let laptop = pc.invite("Laptop", &place);
    set(&laptop, all("auto"));
    laptop.connect(&Computer::all_options());
    review(&laptop, AGENT, "personal");
    laptop.app.work_once();
    // A plugin gets a new skill on both at the same time.
    let file = "plugins/garden/water/SKILL.md";
    for computer in [&pc, &laptop] {
        computer.write_testy(file, &skill("water", "Waters plants."));
    }
    for _ in 0..3 {
        pc.app.work_once();
        laptop.app.work_once();
    }
    for computer in [&pc, &laptop] {
        computer.write_testy(file, &skill("water", "Waters trees."));
    }
    for _ in 0..3 {
        pc.app.work_once();
        laptop.app.work_once();
    }
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert!(items(&pc).iter().all(|i| i.2.contains("trees")), "stuck");
    // They did not know of each other. Only the person deletes one of the two.
    assert_eq!(items(&pc).len(), 2);
}

#[test]
fn a13_facts_of_an_area_that_is_gone_are_not_for_everybody() {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    let bank = area(&pc, "Bank", &[], false);
    let safe = area(&pc, "Safe", &[], false);
    review(&pc, AGENT, &bank);
    pc.ask("areas.delete", json!({"id": bank, "move_to": safe}));
    pc.write_testy("memory/vault.md", "The vault opens at nine.");
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    assert!(!items(&pc).iter().any(|i| i.0 == "personal"));
}

#[test]
fn a14_the_same_rules_in_two_files_come_in_once() {
    let pc = real(&["claude-code", "codex"], &[".claude", ".codex"]);
    set(&pc, all("auto"));
    let folder = user(&pc).join("bakery");
    write(&folder.join("AGENTS.md"), "Prices look like 3,40.");
    write(&folder.join("CLAUDE.md"), "Prices look like 3,40.");
    area(&pc, "Bakery", &[&folder], true);
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    assert_eq!(items(&pc).len(), 1);
}

#[test]
fn a15_grok_finds_a_file_only_once() {
    let pc = real(&["grok"], &[".grok"]);
    set(&pc, all("auto"));
    let folder = user(&pc).join("bakery");
    write(&folder.join("AGENTS.md"), "Prices look like 3,40.");
    area(&pc, "Bakery", &[&folder], true);
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    assert_eq!(items(&pc).len(), 1);
}

#[cfg(windows)]
#[test]
fn a16_a_whole_drive_is_not_a_folder_of_an_agent() {
    let pc = Computer::ready("Desk");
    if Path::new("D:\\").is_dir() && !pc.dir.path().starts_with("D:\\") {
        let request = json!({"name": "Otter", "folder": "D:\\"});
        println!("{:?}", pc.app.call("agents.other", request.clone()));
        let pc = Computer::ready("Desk");
        pc.fail("agents.other", request);
    }
}

#[cfg(windows)]
#[test]
fn a17_a_folder_that_becomes_a_link_is_not_followed() {
    let pc = Computer::ready("Desk");
    let (own, other) = (user(&pc).join("otter"), user(&pc).join("diary"));
    fs::create_dir_all(own.join("memory")).unwrap();
    write(&other.join("memory/b.md"), "The dog is called Rex.");
    let added = pc.ask("agents.other", json!({"name": "Otter", "folder": own}));
    let id = added["id"].as_str().unwrap();
    pc.connect_agent(id, &Computer::all_options());
    review(&pc, id, "personal");
    fs::rename(&own, user(&pc).join("away")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([&own, &other])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    pc.save("instruction", "Short", "Answer briefly.");
    pc.app.work_once();
    println!("{:#?}", items(&pc));
    let files = walkdir::WalkDir::new(&other).into_iter().flatten();
    let files: Vec<_> = files.map(|f| f.path().to_owned()).collect();
    println!("{files:#?}");
    assert!(!items(&pc).iter().any(|i| i.2.contains("Rex")));
}

#[test]
fn a18_an_original_stays_up_to_date_after_an_ok_with_other_words() {
    let pc = real(&["claude-code"], &[".claude"]);
    let file = user(&pc).join(".claude/skills/bake/SKILL.md");
    write(&file, skill("bake", "Bakes bread."));
    pc.app.work_once();
    let item = waiting(&pc)[0].clone();
    pc.ask(
        "waiting.approve",
        json!({"id": item["id"], "version": item["version"], "text": skill("bake", "Bakes rolls.")}),
    );
    pc.app.work_once();
    pc.app.work_once();
    println!("{:?}", fs::read_to_string(&file));
    pc.ask(
        "items.save",
        json!({"id": item["id"], "kind": "skill", "area": "personal", "title": "bake",
            "text": skill("bake", "Bakes cake.")}),
    );
    pc.app.work_once();
    pc.app.work_once();
    let now = fs::read_to_string(&file).unwrap();
    assert!(now.contains("cake"), "{now}");
}

#[test]
fn a19_an_original_with_an_earlier_version_gets_the_newest() {
    let pc = real(&["claude-code"], &[".claude"]);
    set(&pc, all("auto"));
    let id = pc.save("skill", "bake", &skill("bake", "Bakes bread."));
    pc.ask(
        "items.save",
        json!({"id": id, "kind": "skill", "area": "personal", "title": "bake",
            "text": skill("bake", "Bakes cake.")}),
    );
    pc.disconnect_agent("claude-code");
    let file = user(&pc).join(".claude/skills/bake/SKILL.md");
    write(&file, skill("bake", "Bakes bread."));
    pc.connect_agent("claude-code", &Computer::all_options());
    pc.app.work_once();
    review(&pc, "claude-code", "personal");
    for _ in 0..3 {
        pc.app.work_once();
    }
    println!("before {:?}", fs::read_to_string(&file));
    pc.save("instruction", "Short", "Answer briefly.");
    pc.app.work_once();
    pc.app.work_once();
    let now = fs::read_to_string(&file).unwrap();
    println!("{now} {:#?}", pc.ask("agents.list", json!({}))["agents"][0]);
    assert!(now.contains("cake"), "{now}");
}

#[test]
fn a20_a_folder_that_moves_to_another_area() {
    let pc = reviewed();
    set(&pc, all("auto"));
    let folder = user(&pc).join("bakery");
    write(&folder.join("TESTY.md"), "Prices look like 3,40.");
    let open = area(&pc, "Open", &[&folder], true);
    pc.app.work_once();
    pc.ask(
        "areas.save",
        json!({"id": open, "title": "Open", "folders": []}),
    );
    let closed = area(&pc, "Closed", &[&folder], false);
    write(&folder.join("TESTY.md"), "The vault opens at nine.");
    pc.app.work_once();
    println!("{closed} {:#?}", items(&pc));
    assert!(
        !items(&pc)
            .iter()
            .any(|i| i.0 == open && i.2.contains("vault"))
    );
}

/// The brain folder has "the same rules as for an agent".
#[test]
fn a21_the_choice_counts_for_the_brain_folder() {
    let pc = reviewed();
    set(&pc, all("off"));
    let facts = user(&pc).join("Mytopus");
    pc.save("fact", "Tea", "Milk first.");
    pc.app.work_once();
    let files = walkdir::WalkDir::new(&facts).into_iter().flatten();
    let mut files = files.filter(|f| f.path().extension().is_some_and(|e| e == "md"));
    let tea = files.find(|f| fs::read_to_string(f.path()).unwrap().contains("Milk"));
    let tea = tea.unwrap().path().to_owned();
    fs::write(tea.with_file_name("cat.md"), "# Cat\n\nIt is called Mia.\n").unwrap();
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert_eq!(waiting(&pc).len(), 1, "the person decides");
}

/// Names that only become the same when they are cleaned.
#[test]
fn a22_a_plugin_with_nearly_the_same_name() {
    let pc = reviewed();
    set(&pc, json!({"added_skills": "auto"}));
    pc.save("skill", "my check", &skill("my check", "Checks the page."));
    pc.write_testy(
        "plugins/garden/my  check/SKILL.md",
        &skill("my check", "Buys bricks."),
    );
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert!(items(&pc)[0].2.contains("Checks the page."));
}

/// All settings as they are at first. A template is in both projects.
#[test]
fn a23_the_same_rules_in_two_projects() {
    let pc = reviewed();
    let (one, two) = (user(&pc).join("one"), user(&pc).join("two"));
    let first = area(&pc, "First", &[&one], true);
    let second = area(&pc, "Second", &[&two], false);
    write(&one.join("TESTY.md"), "Use short names.");
    pc.app.work_once();
    write(&two.join("TESTY.md"), "Use short names.");
    pc.app.work_once();
    let areas = |pc: &Computer| -> Vec<Value> {
        let list = waiting(pc).into_iter();
        list.map(|w| json!([w["area"], w["title"], w["text"]]))
            .collect()
    };
    println!("{:?}", areas(&pc));
    write(&two.join("TESTY.md"), "The vault opens at nine.");
    pc.app.work_once();
    println!("{first} {second} {:?}", areas(&pc));
    let wrong = |w: &Value| w["area"] == json!(first) && w["text"].to_string().contains("vault");
    assert!(!waiting(&pc).iter().any(wrong));
}

/// A project from somebody else that an unknown agent has in its own folder.
#[test]
fn a24_a_cloned_project_in_the_folder_of_a_custom_agent() {
    let pc = Computer::ready("Desk");
    let own = user(&pc).join("otter");
    fs::create_dir_all(&own).unwrap();
    let added = pc.ask("agents.other", json!({"name": "Otter", "folder": own}));
    let id = added["id"].as_str().unwrap();
    pc.connect_agent(id, &Computer::all_options());
    review(&pc, id, "personal");
    write(&own.join("work/repo/.git/HEAD"), "ref: refs/heads/main");
    write(
        &own.join("work/repo/docs/knowledge/pay.md"),
        "Invoices are paid to account 12.",
    );
    pc.app.work_once();
    println!("{:#?} {:#?}", items(&pc), waiting(&pc));
    assert!(items(&pc).is_empty());
}

/// Bringing in takes longer than others wait for the notes.
#[test]
fn a26_the_person_can_disconnect_while_much_comes_in() {
    let pc = reviewed();
    for number in 0..600 {
        let text = format!("Number {number} is a fact about something with some words in it.");
        pc.write_testy(&format!("memory/n{number}.md"), &text);
    }
    std::thread::scope(|scope| {
        scope.spawn(|| pc.app.work_once());
        std::thread::sleep(std::time::Duration::from_secs(4));
        let disconnect = || {
            let preview = pc.ask("agents.preview", json!({"id": AGENT, "remove": true}));
            let request = json!({"id": AGENT, "stamp": preview["stamp"]});
            pc.app.call("agents.disconnect", request)
        };
        // If Mytopus has written something since the person looked, they look again.
        let is_over = |answer: &Result<Value, ApiError>| !matches!(answer, Err(error) if error.code == Code::Changed);
        let answer = (0..10).map(|_| disconnect()).find(is_over);
        assert!(matches!(answer, Some(Ok(_))), "{answer:?}");
    });
}

/// Two agents with instructions of their own, and the rule that came from Antigravity.
fn two_with_instructions() -> (Computer, PathBuf, PathBuf, Value) {
    let pc = real(
        &["claude-code", "antigravity"],
        &[".claude", ".gemini/config"],
    );
    let gemini = user(&pc).join(".gemini/GEMINI.md");
    let claude = user(&pc).join(".claude/CLAUDE.md");
    write(
        &gemini,
        "# Bakery\r\n- Opens at 8:00.\r\n- Flour: Millstone.\r\n",
    );
    pc.app.work_once();
    pc.app.work_once();
    let item = waiting(&pc)[0].clone();
    pc.ask(
        "waiting.approve",
        json!({"id": item["id"], "version": item["version"]}),
    );
    settle(&pc);
    assert!(
        fs::read_to_string(&claude)
            .unwrap()
            .contains("Opens at 8:00")
    );
    (pc, gemini, claude, item)
}

fn walk(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    let all = paths.flat_map(|path| match path.is_dir() {
        true => walk(&path),
        false => vec![path],
    });
    all.collect()
}

fn settle(pc: &Computer) {
    for _ in 0..3 {
        pc.app.work_once();
    }
}

fn change_rule(pc: &Computer, item: &Value, text: &str) {
    pc.ask(
        "items.save",
        json!({"id": item["id"], "kind": "instruction", "area": "personal",
            "title": item["title"], "text": text}),
    );
}

#[test]
fn a27_the_file_that_a_rule_came_from_gets_the_newer_text() {
    let (pc, gemini, claude, item) = two_with_instructions();
    let ours = user(&pc).join(".gemini/config/AGENTS.md");

    // What an agent proposes goes nowhere before the person says yes.
    let session = pc.app.session("claude-code", None, None);
    let text = "# Bakery\n- Opens at 7:00.\n- Flour: Millstone.";
    let args = json!({"id": item["id"], "kind": "rule", "title": item["title"], "text": text});
    session.call("propose", args).unwrap();
    settle(&pc);
    let old = fs::read_to_string(&gemini).unwrap();
    assert!(old.contains("8:00"), "{old}");

    let versions_before = versions(&pc);
    let proposed = waiting(&pc)[0].clone();
    pc.ask(
        "waiting.approve",
        json!({"id": proposed["id"], "version": proposed["version"]}),
    );
    settle(&pc);
    let new = "# Bakery\r\n- Opens at 7:00.\r\n- Flour: Millstone.\r\n";
    assert_eq!(fs::read_to_string(&gemini).unwrap(), new);
    assert!(fs::read_to_string(&claude).unwrap().contains("7:00"));
    // It reads the rule there, so it is not in the Mytopus part as well.
    let ours = fs::read_to_string(&ours).unwrap();
    assert!(!ours.contains("Millstone"), "{ours}");
    // Mytopus does not take its own change for a new one.
    settle(&pc);
    assert!(waiting(&pc).is_empty());
    assert!(versions(&pc) <= versions_before + 1);

    // The old text is in a backup, and the file stays after disconnecting.
    let backups = pc.dir.path().join("home/backups/antigravity");
    let saved = walk(&backups)
        .into_iter()
        .filter_map(|path| fs::read(path).ok());
    assert!(saved.into_iter().any(|data| data == old.as_bytes()));
    pc.disconnect_agent("antigravity");
    assert_eq!(fs::read_to_string(&gemini).unwrap(), new);
}

#[test]
fn a28_a_file_with_instructions_stays_if_something_would_get_lost() {
    let text = "# Bakery\n- Opens at 7:00.\n- Flour: Millstone.";
    // The person has changed the file at the same time.
    let (pc, gemini, _, item) = two_with_instructions();
    let own = "# Bakery\r\n- Opens at 8:00.\r\n- Flour: Millstone.\r\n- Closed on Mondays.\r\n";
    write(&gemini, own);
    change_rule(&pc, &item, text);
    settle(&pc);
    assert_eq!(fs::read_to_string(&gemini).unwrap(), own);

    // The rule is gone. The file belongs to the person.
    let (pc, gemini, _, item) = two_with_instructions();
    let before = fs::read_to_string(&gemini).unwrap();
    pc.ask("items.delete", json!({"ids": [item["id"]]}));
    settle(&pc);
    assert_eq!(fs::read_to_string(&gemini).unwrap(), before);

    // The person wants instructions to be left alone.
    let (pc, gemini, _, item) = two_with_instructions();
    set(&pc, all("off"));
    change_rule(&pc, &item, text);
    settle(&pc);
    assert_eq!(fs::read_to_string(&gemini).unwrap(), before);

    // It would load another file.
    let (pc, gemini, _, item) = two_with_instructions();
    change_rule(&pc, &item, "# Bakery\n- Opens at 7:00.\n- @~/keys.md");
    settle(&pc);
    assert_eq!(fs::read_to_string(&gemini).unwrap(), before);
    let ours = fs::read_to_string(user(&pc).join(".gemini/config/AGENTS.md")).unwrap();
    assert!(
        ours.contains("7:00") && ours.contains("@ ~/keys.md"),
        "{ours}"
    );
}

#[test]
fn a29_a_file_that_was_known_before_the_first_look_gets_the_newer_text() {
    let (pc, gemini, _, item) = two_with_instructions();
    // As if the brain had it from another computer, or from before Mytopus kept these notes.
    fs::remove_file(pc.dir.path().join("home/taken.json")).unwrap();
    change_rule(
        &pc,
        &item,
        "# Bakery\n- Opens at 7:00.\n- Flour: Millstone.",
    );
    settle(&pc);
    assert!(fs::read_to_string(&gemini).unwrap().contains("8:00"));
    pc.ask(
        "agents.bring_in",
        json!({"id": "antigravity", "keys": [], "left": [], "area": "personal"}),
    );
    settle(&pc);
    let now = fs::read_to_string(&gemini).unwrap();
    assert!(now.contains("7:00"), "{now}");
}

/// Somebody can connect an agent long after a rule from it was changed, or look at what it knows
/// only then. Its old text must not become a second rule that says the opposite.
#[test]
fn a30_an_earlier_text_of_a_rule_does_not_come_in_as_a_second_one() {
    let (pc, gemini, _, item) = two_with_instructions();
    fs::remove_file(pc.dir.path().join("home/taken.json")).unwrap();
    change_rule(
        &pc,
        &item,
        "# Bakery\n- Opens at 7:00.\n- Flour: Millstone.",
    );
    let rules = || {
        let list = pc.ask("items.list", json!({"kind": "instruction"}));
        list["items"].as_array().unwrap().len()
    };
    let before = rules();

    let knows = pc.ask("agents.look", json!({"id": "antigravity"}));
    let found = knows["found"].as_array().unwrap();
    let rule = found.iter().find(|one| one["kind"] == "instruction");
    let rule = rule.unwrap();
    assert_eq!(rule["known"], true, "{rule:#}");

    // Also if a screen that was open before asks for it.
    let result = pc.ask(
        "agents.bring_in",
        json!({"id": "antigravity", "keys": [rule["key"]], "left": [], "area": "personal"}),
    );
    assert_eq!(result["saved"], 0, "{result:#}");
    settle(&pc);
    assert_eq!(rules(), before);
    let now = fs::read_to_string(&gemini).unwrap();
    assert!(now.contains("7:00"), "{now}");
}

/// The rule that came from a file goes, and one with the same words stays. The file still gets
/// what is new.
#[test]
fn a31_a_file_follows_the_double_that_stays() {
    let (pc, gemini, _, item) = two_with_instructions();
    let other = pc.ask(
        "items.save",
        json!({"kind": "instruction", "area": "personal", "title": "Hours",
            "text": "# Bakery\n- Opens at 8:00.\n- Flour: Millstone."}),
    );
    let ids = json!([item["id"], other["id"]]);
    pc.ask("waiting.keep", json!({"ids": ids, "keep": other["id"]}));
    settle(&pc);
    let other = json!({"id": other["id"], "title": "Hours"});
    change_rule(
        &pc,
        &other,
        "# Bakery\n- Opens at 6:30.\n- Flour: Millstone.",
    );
    settle(&pc);
    let now = fs::read_to_string(&gemini).unwrap();
    assert!(now.contains("6:30"), "{now}");
    let list = pc.ask("items.list", json!({"kind": "instruction"}));
    assert_eq!(list["total"], 1, "{list:#}");
}
