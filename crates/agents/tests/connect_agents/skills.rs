//! Copies of skills, also in the folder that several agents share.

use std::fs;

use mytopus_agents::Wanted;
use mytopus_agents::connectors::all;

use crate::computer::*;

const NOTES: &str = ".agents/.mytopus.json";
const SHARED: &str = ".agents/skills/tea-time/SKILL.md";

fn with_skills(names: &[&str]) -> Wanted {
    Wanted {
        skills: names.iter().map(|name| skill(name, "Text.")).collect(),
        ..nothing()
    }
}

#[test]
fn every_agent_gets_them_where_it_looks_for_them() {
    let hermes = if cfg!(windows) {
        "AppData/Local/hermes/skills/mytopus"
    } else {
        ".hermes/skills/mytopus"
    };
    for (id, folder) in [
        ("claude-code", ".claude/skills"),
        ("codex", ".agents/skills"),
        ("cursor", ".agents/skills"),
        ("grok", ".agents/skills"),
        ("copilot", ".agents/skills"),
        ("antigravity", ".gemini/config/skills"),
        ("opencode", ".agents/skills"),
        ("hermes", hermes),
        ("dsh", ".agents/skills"),
        ("general", ".agents/skills"),
    ] {
        let mut computer = Computer::new();
        computer.connect(id, &wanted());
        for (name, data) in &wanted().skills[0].files {
            let copy = fs::read(computer.path(&format!("{folder}/tea-time/{name}"))).unwrap();
            assert_eq!(&copy, data, "{id}");
        }
        let count = |computer: &Computer| {
            let names = computer.tree().into_keys();
            names.filter(|name| name.ends_with("SKILL.md")).count()
        };
        assert_eq!(count(&computer), 1, "{id}");

        computer.connect(id, &wanted_later());
        let text = computer.read(&format!("{folder}/tea-time/SKILL.md"));
        assert!(text.contains("green"));
        assert!(computer.has(&format!("{folder}/tea-time/cups.md")));
        assert!(!computer.has(&format!("{folder}/tea-time/scripts")));
        assert!(computer.has(&format!("{folder}/coffee/SKILL.md")));

        computer.connect(id, &with_skills(&["coffee"]));
        assert!(!computer.has(&format!("{folder}/tea-time")));
        // This file would switch all other skills of Claude Code off.
        assert!(!computer.has(".claude/skills/manifest.json"));
        computer.disconnect(id);
        assert_eq!(count(&computer), 0, "{id}");
    }
}

#[test]
fn all_agents_at_once_leave_no_trace() {
    // Every real computer has these folders, for more than just agents.
    let mut computer = Computer::with(&[("AppData/x", ""), (".config/x", "")]);
    let before = computer.tree();
    let ids: Vec<&str> = all().iter().map(|agent| agent.id()).collect();
    for id in &ids {
        computer.connect(id, &wanted());
    }
    for id in &ids {
        computer.connect(id, &wanted_later());
    }
    for id in &ids {
        computer.disconnect(id);
    }
    check_same(&computer.tree(), &before);
}

#[test]
fn a_shared_skill_stays_as_long_as_one_agent_needs_it() {
    let mut computer = Computer::new();
    computer.connect("codex", &with_skills(&["tea-time", "coffee"]));
    computer.connect("copilot", &with_skills(&["tea-time"]));
    computer.disconnect("codex");
    assert!(computer.has(SHARED));
    assert!(!computer.has(".agents/skills/coffee"));
    // The other agent does not even notice.
    let plan = computer.plan("copilot", &with_skills(&["tea-time"]));
    assert_eq!(names(&plan.unwrap()), [""; 0]);
    computer.disconnect("copilot");
    assert!(!computer.has(".agents"));

    // One agent alone stops using it.
    computer.connect("codex", &with_skills(&["tea-time"]));
    computer.connect("copilot", &with_skills(&["tea-time"]));
    computer.connect("copilot", &nothing());
    assert!(computer.has(SHARED));
    computer.disconnect("codex");
    assert!(!computer.has(SHARED));
}

#[test]
fn the_folder_of_the_person_stays() {
    let mut computer = Computer::with(&[(".agents/skills/mine/SKILL.md", "x")]);
    computer.connect("codex", &with_skills(&["tea-time"]));
    computer.connect("dsh", &with_skills(&["tea-time"]));
    computer.disconnect("dsh");
    computer.disconnect("codex");
    assert_eq!(
        computer.tree().into_keys().collect::<Vec<_>>(),
        [
            ".agents",
            ".agents/skills",
            ".agents/skills/mine",
            ".agents/skills/mine/SKILL.md"
        ]
    );
}

#[test]
fn a_change_for_one_agent_reaches_all_that_share_the_skill() {
    let mut computer = Computer::new();
    let mut wanted = with_skills(&["tea-time"]);
    computer.connect("codex", &wanted);
    computer.connect("copilot", &wanted);
    wanted.skills = vec![skill("tea-time", "New text.")];
    computer.connect("codex", &wanted);
    assert!(computer.read(SHARED).contains("New text."));
    // The older record of the other agent is no reason to think that the person changed it.
    assert_eq!(computer.connect("copilot", &wanted), [""; 0]);
    assert_eq!(computer.disconnect("codex"), [""; 0]);
    assert_eq!(computer.disconnect("copilot"), [""; 0]);
    check_same(&computer.tree(), &Tree::new());
}

#[test]
fn an_agent_does_not_get_the_same_skill_twice() {
    let mut computer = Computer::new();
    let wanted = with_skills(&["tea-time"]);
    computer.connect("claude-code", &wanted);
    // Both of them read the folder of Claude Code, too.
    for id in ["cursor", "opencode"] {
        assert_eq!(computer.connect(id, &wanted), [""; 0]);
        assert!(!computer.has(SHARED), "{id}");
    }
    computer.disconnect("claude-code");
    computer.connect("cursor", &wanted);
    assert!(computer.has(SHARED));

    // The person has a skill that calls itself the same, but says something else.
    let mut computer = Computer::with(&[(
        ".copilot/skills/kettle/SKILL.md",
        "---\nname: tea-time\n---\nMy own way.",
    )]);
    let notes = computer.connect("copilot", &wanted);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].starts_with("There is already a skill \"tea-time\" for GitHub Copilot in "));
    assert!(!computer.has(".agents"));
}

#[test]
fn a_copy_that_the_person_changed_is_theirs() {
    for (id, folder) in [("claude-code", ".claude"), ("codex", ".agents")] {
        let agent = agent(id).name();
        for file in ["SKILL.md", "scripts/run it.py"] {
            let mut computer = Computer::new();
            computer.connect(id, &with_skills(&["tea-time", "coffee"]));
            computer.write(&format!("{folder}/skills/tea-time/{file}"), "mine");
            let changed = computer.tree();

            let mut newer = with_skills(&["coffee"]);
            newer.skills.push(skill("tea-time", "New text."));
            let note = format!(
                "You changed the skill \"tea-time\" in {agent}, so Mytopus leaves it as it is."
            );
            assert_eq!(computer.connect(id, &newer), [note]);
            check_same(&computer.tree(), &changed);

            let note = format!("You changed the skill \"tea-time\" in {agent}, so it stays.");
            assert_eq!(computer.disconnect(id), [note]);
            let skill = format!("{folder}/skills/tea-time/");
            for name in ["SKILL.md", "scripts/run it.py"] {
                let name = format!("{skill}{name}");
                assert_eq!(computer.tree()[&name], changed[&name]);
            }
            assert!(!computer.has(&format!("{folder}/skills/coffee")));
            assert!(!computer.has(NOTES));
        }
    }
}

#[test]
fn a_skill_of_the_person_with_the_same_name_is_never_touched() {
    for (id, folder) in [("claude-code", ".claude"), ("codex", ".agents")] {
        let own = format!("{folder}/skills/tea-time");
        // Another skill, an unfinished one, and something that is no folder.
        for (name, taken) in [
            (format!("{own}/SKILL.md"), true),
            (format!("{own}/scripts/run it.py"), true),
            (own.clone(), true),
            (format!("{own}/my notes.txt"), false),
        ] {
            let mut computer = Computer::with(&[(&name, "mine")]);
            let notes = computer.connect(id, &with_skills(&["tea-time"]));
            assert_eq!(notes.len(), usize::from(taken), "{name}: {notes:?}");
            computer.connect(id, &nothing());
            computer.connect(id, &with_skills(&["tea-time"]));
            computer.disconnect(id);
            assert_eq!(computer.read(&name), "mine");
            assert_eq!(
                computer.has(&format!("{own}/SKILL.md")),
                name.ends_with("SKILL.md")
            );
        }
    }
}

#[test]
fn a_skill_that_is_already_there_is_not_claimed() {
    for (id, folder) in [("claude-code", ".claude"), ("codex", ".agents")] {
        let mut computer = Computer::new();
        for (name, data) in &skill("tea-time", "Text.").files {
            computer.write(&format!("{folder}/skills/tea-time/{name}"), data);
        }
        let before = computer.tree();
        let notes = computer.connect(id, &with_skills(&["tea-time"]));
        assert_eq!(notes, [""; 0]);
        assert!(computer.record(id).files.is_empty());
        // The brain has a newer one. Theirs stays all the same.
        let mut newer = nothing();
        newer.skills.push(skill("tea-time", "New text."));
        assert_eq!(computer.connect(id, &newer).len(), 1);
        computer.disconnect(id);
        check_same(&computer.tree(), &before);
    }
}

/// The brain keeps every text in one form. On Windows, many files of people have other line ends,
/// and texts from web pages can have marks where a long word may be divided.
#[test]
fn a_skill_that_only_looks_different_is_the_same() {
    let ours = skill("tea-time", "Make tea.");
    let text = String::from_utf8(ours.files["SKILL.md"].clone()).unwrap();
    let mut wanted = nothing();
    wanted.skills.push(ours);
    let same = [
        windows(&text),
        format!("\u{feff}{text}"),
        format!("{text} \r\n\n"),
        text.trim_end().to_owned(),
        windows(&text.replace("Make", "Ma\u{ad}ke")),
    ];
    // One word is a difference, and so is a space in the middle, or something that nobody sees but
    // the agent.
    let different = [
        text.replace("Make", "Drink"),
        text.replace("Make tea", "Make  tea"),
        text.replace("Make tea", "Make\u{200b} tea"),
    ];
    let same = same.iter().map(|theirs| (theirs, 0));
    let all: Vec<_> = same
        .chain(different.iter().map(|theirs| (theirs, 1)))
        .collect();
    for (id, folder) in [
        ("claude-code", ".claude/skills/tea-time"),
        ("codex", ".agents/skills/tea-time"),
        // Not the folder for our copies, but the agent reads it as well.
        ("copilot", ".copilot/skills/tea-time"),
    ] {
        for (theirs, notes) in &all {
            let mut computer = Computer::new();
            computer.write(&format!("{folder}/SKILL.md"), theirs);
            computer.write(&format!("{folder}/scripts/run it.py"), "print('hi')\r\n");
            let before = computer.tree();
            let now = computer.connect(id, &wanted);
            assert_eq!(now.len(), *notes, "{id}: {theirs:?}: {now:?}");
            assert!(computer.record(id).files.is_empty());
            computer.disconnect(id);
            check_same(&computer.tree(), &before);
        }
    }
}

#[test]
fn a_deleted_copy_comes_back() {
    let mut computer = Computer::new();
    computer.connect("codex", &with_skills(&["tea-time"]));
    fs::remove_dir_all(computer.path(".agents/skills")).unwrap();
    computer.connect("codex", &with_skills(&["tea-time"]));
    assert!(computer.has(SHARED));
    fs::remove_dir_all(computer.path(".agents")).unwrap();
    computer.disconnect("codex");
    assert!(!computer.has(".agents"));
}

/// Every agent also remembers its own copies.
#[test]
fn lost_or_damaged_notes_are_no_problem() {
    for damaged in ["", "{\"skills\": 1}", "null"] {
        let mut computer = Computer::new();
        computer.connect("codex", &with_skills(&["tea-time"]));
        computer.write(NOTES, damaged);
        computer.connect("codex", &with_skills(&["coffee"]));
        assert!(!computer.has(SHARED));
        computer.write(NOTES, damaged);
        computer.disconnect("codex");
        assert!(!computer.has(".agents/skills"));
    }
}

#[test]
fn bad_skills_are_left_out() {
    let mut wanted = with_skills(&[
        "", ".", "..", "../tea", "a/b", "a\\b", "C:", "nul", "a.b", "tea ", "Tea-Time", "tea-time",
    ]);
    for name in [
        "../../x",
        "/x",
        "C:\\x",
        "a/../../../x",
        "con",
        "skill.md",
        "a\0b",
    ] {
        let number = wanted.skills.len();
        let mut bad = skill(&format!("bad{number}"), "Text.");
        bad.files.insert(name.to_owned(), b"x".to_vec());
        wanted.skills.push(bad);
    }
    let mut empty = skill("empty", "Text.");
    empty.files.remove("SKILL.md");
    wanted.skills.push(empty);
    for id in ["claude-code", "codex"] {
        let mut computer = Computer::new();
        let notes = computer.connect(id, &wanted);
        assert_eq!(notes.len(), wanted.skills.len() - 1, "{notes:#?}");
        let mut skills = computer.record(id).files.into_keys();
        assert!(skills.all(|path| path.to_str().unwrap().contains("Tea-Time")));
        computer.disconnect(id);
        check_same(&computer.tree(), &Tree::new());
    }
}
