//! Skills, instructions and files that belong to the person, and that the brain has in a newer
//! version. They are brought up to date where they are, but only if nothing can get lost.

use std::fs;

use mytopus_agents::{AgentError, Reworded, Skill, Wanted};
use sha2::{Digest, Sha256};

use crate::computer::*;

const COMMAND: &str = ".claude/commands/team/deploy.md";
const BAKE: &str = ".claude/skills/bake";

fn hash(data: &[u8]) -> String {
    let hash = Sha256::digest(data);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The brain has everything that is in this folder, or this file, as an earlier version.
fn settle(computer: &Computer, wanted: &mut Wanted, place: &str) {
    for (name, data) in computer.tree() {
        let is_in = name == place || name.starts_with(&format!("{place}/"));
        if let Some(data) = data.filter(|_| is_in) {
            wanted.settled.insert(computer.path(&name), hash(&data));
        }
    }
}

fn write_skill(computer: &Computer, place: &str, skill: &Skill) {
    for (name, data) in &skill.files {
        computer.write(&format!("{place}/{name}"), data);
    }
}

/// The first version has a file that the second one does not have, and the other way round.
fn versions() -> (Skill, Skill) {
    let old = skill("bake", "Bake bread.");
    let mut new = skill("bake", "Bake cake.");
    new.files.remove("scripts/run it.py");
    new.files.insert("more/cups.md".into(), b"Two.".to_vec());
    (old, new)
}

fn wanting(skill: &Skill) -> Wanted {
    Wanted {
        skills: vec![skill.clone()],
        ..nothing()
    }
}

#[test]
fn an_earlier_version_is_brought_up_to_date_where_it_is() {
    let (old, new) = versions();
    for (id, place) in [
        ("claude-code", BAKE),
        ("claude-code", ".claude/skills/group/bake"),
        ("codex", ".agents/skills/bake"),
        ("codex", ".codex/skills/my bread"),
        ("copilot", ".agents/skills/group/bake"),
        (CUSTOM, "my otter/deep/er/bake"),
    ] {
        let mut computer = Computer::new();
        write_skill(&computer, place, &old);
        let mut wanted = wanting(&new);
        settle(&computer, &mut wanted, place);
        // The brain does not know this one.
        computer.write(&format!("{place}/my notes.txt"), "Mine.");

        let plan = computer.plan(id, &wanted).unwrap();
        let name = computer.agent(id).name();
        let why = format!("Updates your skill \"bake\" in {name}");
        let changes = plan.changes.iter().filter(|change| change.why == why);
        assert_eq!(changes.count(), 3, "{id}: {place}");
        // The person made it, so it gets a backup.
        assert!(plan.own.is_empty());

        assert_eq!(computer.connect(id, &wanted), [""; 0], "{id}: {place}");
        for (name, data) in &new.files {
            let there = &computer.tree()[&format!("{place}/{name}")];
            assert_eq!(there.as_ref(), Some(data));
        }
        assert!(!computer.has(&format!("{place}/scripts/run it.py")));
        assert_eq!(computer.read(&format!("{place}/my notes.txt")), "Mine.");
        let files = computer.tree().into_keys();
        assert_eq!(files.filter(|name| name.ends_with("SKILL.md")).count(), 1);

        // It is still theirs: it is found, and it stays if the brain has it no more, and after
        // disconnecting.
        assert!(computer.record(id).files.is_empty());
        assert!(!computer.has(".agents/.mytopus.json"));
        assert_eq!(computer.found(id).len(), 1);
        let in_place = |computer: &Computer| -> Tree {
            let tree = computer.tree().into_iter();
            tree.filter(|(name, _)| name.starts_with(place)).collect()
        };
        let updated = in_place(&computer);
        computer.connect(id, &nothing());
        check_same(&in_place(&computer), &updated);
        computer.connect(id, &wanted);
        computer.disconnect(id);
        check_same(&in_place(&computer), &updated);
    }
}

#[test]
fn it_stays_if_something_would_get_lost() {
    let (old, new) = versions();
    for place in [BAKE, ".claude/skills/group/bake"] {
        for (what, name, text) in [
            ("a file that would change", "SKILL.md", Some("My own way.")),
            (
                "a file that would go away",
                "scripts/run it.py",
                Some("mine"),
            ),
            ("a new file in the way", "more/cups.md", Some("Mine.")),
            ("a folder in the way", "more/cups.md/x", Some("Mine.")),
            ("a deleted file that would come back", "more/cups.md", None),
            ("the brain does not have it", "", None),
        ] {
            let mut computer = Computer::new();
            write_skill(&computer, place, &old);
            let file = format!("{place}/{name}");
            if text.is_none() && !name.is_empty() {
                computer.write(&file, "One.");
            }
            let mut wanted = wanting(&new);
            settle(&computer, &mut wanted, place);
            match text {
                Some(text) => computer.write(&file, text),
                None if name.is_empty() => wanted.settled.clear(),
                None => fs::remove_file(computer.path(&file)).unwrap(),
            }
            computer.connect("claude-code", &nothing());
            let before = computer.tree();
            let notes = computer.connect("claude-code", &wanted);
            assert_eq!(notes.len(), 1, "{what}: {notes:?}");
            assert!(notes[0].starts_with("There is already "), "{notes:?}");
            check_same(&computer.tree(), &before);
        }
    }
}

#[test]
fn what_nobody_wants_is_not_touched() {
    let (old, _) = versions();
    let mut computer = Computer::new();
    write_skill(&computer, BAKE, &old);
    computer.write(COMMAND, "Deploy it.");
    let before = computer.tree();
    let mut wanted = nothing();
    settle(&computer, &mut wanted, ".claude");
    let plan = computer.plan("claude-code", &wanted).unwrap();
    assert_eq!(names(&plan), [".claude.json"]);
    computer.connect("claude-code", &wanted);
    computer.disconnect("claude-code");
    check_same(&computer.tree(), &before);
}

/// Only the person's own things. The others belong to somebody else, who brings them up to date.
#[test]
fn skills_from_elsewhere_are_never_changed() {
    let (old, new) = versions();
    let hermes = if cfg!(windows) {
        "AppData/Local/hermes/skills"
    } else {
        ".hermes/skills"
    };
    for (id, place) in [
        ("claude-code", ".claude/skills/synced/me/bake"),
        (
            "claude-code",
            ".claude/plugins/cache/market/garden/1.0.0/skills/bake",
        ),
        // The folder of another agent.
        ("cursor", BAKE),
        // Not in the settings folder.
        ("antigravity", ".gemini/skills/bake"),
        // It came with the agent.
        ("hermes", &format!("{hermes}/baking/bake")),
    ] {
        let mut computer = Computer::new();
        write_skill(&computer, place, &old);
        computer.write(&format!("{hermes}/.bundled_manifest"), "bake:1234\n");
        let before = computer.tree();
        let mut wanted = wanting(&new);
        settle(&computer, &mut wanted, place);
        let notes = computer.connect(id, &wanted);
        assert_eq!(notes.len(), 1, "{id}: {notes:?}");
        computer.disconnect(id);
        check_same(&computer.tree(), &before);
    }
}

/// These links lead to another folder of the same agent, so they are not even dangerous.
#[test]
fn no_link_is_followed() {
    let (old, new) = versions();
    for (link, place) in [
        (BAKE, BAKE),
        (".claude/skills/bake/scripts", BAKE),
        (".claude/skills/group", ".claude/skills/group/bake"),
    ] {
        let mut computer = Computer::new();
        write_skill(&computer, place, &old);
        let mut wanted = wanting(&new);
        settle(&computer, &mut wanted, place);
        let real = computer.path(".claude/elsewhere");
        fs::rename(computer.path(link), &real).unwrap();
        link_folder(&real, &computer.path(link));

        let notes = computer.connect("claude-code", &wanted);
        assert_eq!(notes.len(), 1, "{link}: {notes:?}");
        for (name, data) in &old.files {
            let there = fs::read(computer.path(&format!("{place}/{name}"))).unwrap();
            assert_eq!(&there, data, "{link}");
        }
        assert!(!computer.has(&format!("{place}/more")));
        computer.disconnect("claude-code");
    }
}

/// Two skills must not take turns in changing the same files.
#[test]
fn each_original_belongs_to_one_skill() {
    // The folder has the name of one skill, and `SKILL.md` that of another one.
    let mut computer = Computer::new();
    let place = ".claude/skills/bread";
    write_skill(&computer, place, &skill("bake", "Bake bread."));
    let mut wanted = nothing();
    settle(&computer, &mut wanted, place);
    let mut bread = skill("bake", "Bake a new bread.");
    bread.name = "bread".into();
    wanted.skills = vec![skill("bake", "Bake cake."), bread];
    computer.connect("claude-code", &wanted);
    let text = computer.read(&format!("{place}/SKILL.md"));
    assert!(text.contains("a new bread"), "{text}");

    // One skill is inside of another one, and the brain has a newer version of both.
    let mut computer = Computer::new();
    let place = ".claude/skills/kitchen";
    let inner = "more/bake/SKILL.md";
    let kitchen = |text: &str| {
        let mut kitchen = skill("kitchen", text);
        let bake = skill("bake", "Bake bread.").files.remove("SKILL.md");
        kitchen.files.insert(inner.to_owned(), bake.unwrap());
        kitchen
    };
    write_skill(&computer, place, &kitchen("Cook."));
    let mut wanted = nothing();
    settle(&computer, &mut wanted, place);
    wanted.skills = vec![kitchen("Cook more."), skill("bake", "Bake cake.")];
    let notes = computer.connect("claude-code", &wanted);
    assert_eq!(notes.len(), 1, "{notes:?}");
    let text = computer.read(&format!("{place}/SKILL.md"));
    assert!(text.contains("Cook more."));
    let text = computer.read(&format!("{place}/{inner}"));
    assert!(text.contains("Bake bread."));
}

#[test]
fn a_file_for_one_agent_is_brought_up_to_date_too() {
    let mut computer = Computer::with(&[(COMMAND, "Deploy it.")]);
    let mut wanted = nothing();
    settle(&computer, &mut wanted, COMMAND);
    let name = "commands/team/deploy.md".to_owned();
    wanted.files.insert(name, b"Deploy it twice.".to_vec());
    let plan = computer.plan("claude-code", &wanted).unwrap();
    let why = "Updates your file \"commands/team/deploy.md\" in Claude Code";
    assert!(plan.changes.iter().any(|change| change.why == why));
    assert!(plan.own.is_empty());

    assert_eq!(computer.connect("claude-code", &wanted), [""; 0]);
    assert_eq!(computer.read(COMMAND), "Deploy it twice.");
    assert!(computer.record("claude-code").files.is_empty());
    assert_eq!(computer.found("claude-code").len(), 2);
    computer.connect("claude-code", &nothing());
    computer.disconnect("claude-code");
    assert_eq!(computer.read(COMMAND), "Deploy it twice.");

    // The person changed it in the meantime.
    computer.write(COMMAND, "My own way.");
    assert_eq!(computer.connect("claude-code", &wanted).len(), 1);
    assert_eq!(computer.read(COMMAND), "My own way.");
}

fn reworded(before: &str, after: &str) -> Reworded {
    let (before, after) = (before.to_owned(), after.to_owned());
    Reworded { before, after }
}

#[test]
fn instructions_get_the_newer_text_where_they_are() {
    for (id, name) in [
        ("claude-code", ".claude/CLAUDE.md"),
        ("claude-code", ".claude/rules/bread.md"),
        ("codex", ".codex/AGENTS.md"),
        ("copilot", ".copilot/copilot-instructions.md"),
        ("antigravity", ".gemini/GEMINI.md"),
        ("antigravity", ".gemini/config/AGENTS.md"),
        ("grok", ".grok/rules/bread.md"),
        (CUSTOM, "my otter/AGENTS.md"),
    ] {
        let mut computer = Computer::with(&[(name, "Open at 8.\n- Be kind.\n")]);
        let mut wanted = wanted();
        computer.connect(id, &wanted);
        let new = reworded("Open at 8.\n- Be kind.", "Open at 7.\n- Be kind.");
        let path = computer.path(name);
        assert!(
            computer
                .agent(id)
                .can_reword(&computer.machine, &path, &new),
            "{id}: {name}"
        );
        wanted.instructions.insert(path, new);

        let plan = computer.plan(id, &wanted).unwrap();
        let agent = computer.agent(id).name();
        let why = format!("Updates your own instructions in {agent}");
        assert_eq!(plan.changes.len(), 1, "{id}: {name}");
        assert_eq!(plan.changes[0].why, why);
        // The person wrote it, so it gets a backup.
        assert!(plan.own.is_empty());
        assert_eq!(computer.connect(id, &wanted), [""; 0], "{id}: {name}");
        let found = "instructions Open at 7.\n- Be kind.".to_owned();
        assert!(
            computer.found(id).contains(&found),
            "{id}: {:?}",
            computer.found(id)
        );

        // It stays theirs.
        computer.disconnect(id);
        assert_eq!(computer.read(name), "Open at 7.\n- Be kind.\n", "{id}");
    }
}

#[test]
fn instructions_stay_if_somebody_changed_them_or_they_are_a_link() {
    let name = ".gemini/GEMINI.md";
    let new = reworded("Open at 8.", "Open at 7.");
    let refuse = |computer: &Computer| {
        let mut wanted = nothing();
        let path = computer.path(name);
        let agent = computer.agent("antigravity");
        assert!(!agent.can_reword(&computer.machine, &path, &new));
        wanted.instructions.insert(path.clone(), new.clone());
        let plan = computer.plan("antigravity", &wanted);
        assert!(matches!(plan, Err(AgentError::Changed(other)) if other == path));
    };
    refuse(&Computer::with(&[(name, "Open at 9.")]));
    refuse(&Computer::new());

    let computer = Computer::with(&[(".gemini/other.md", "Open at 8.")]);
    if link_file(&computer.path(".gemini/other.md"), &computer.path(name)) {
        refuse(&computer);
    }
    let computer = Computer::with(&[("elsewhere/GEMINI.md", "Open at 8.")]);
    link_folder(&computer.path("elsewhere"), &computer.path(".gemini"));
    refuse(&computer);

    // Somewhere else on the computer
    let computer = Computer::new();
    let outside = computer.outside("GEMINI.md");
    fs::write(&outside, "Open at 8.").unwrap();
    let agent = computer.agent("antigravity");
    assert!(!agent.can_reword(&computer.machine, &outside, &new));
}
