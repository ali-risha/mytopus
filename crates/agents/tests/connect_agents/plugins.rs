//! Skills at any depth, of the account and of plugins: whose they are, and that the agent they come
//! from does not get them a second time.

use std::fs;

use mytopus_agents::connectors::needs_its_plugin;
use mytopus_agents::{FoundItem, Source};
use serde_json::json;

use crate::computer::*;

const ID: &str = "claude-code";

fn with_skills(names: &[&str]) -> Computer {
    let computer = Computer::new();
    for name in names {
        let own_name = name.rsplit('/').next().unwrap();
        computer.write(
            &format!("{name}/SKILL.md"),
            format!("---\nname: {own_name}\n---\nIn {name}.\n"),
        );
    }
    computer
}

/// Writes the list of installed plugins of Claude Code.
fn install(computer: &Computer, folder: &str, paths: &[&str]) {
    let entries = paths.iter().map(|path| {
        let path = computer.path(&format!("{folder}/{path}"));
        (
            path.display().to_string(),
            json!([{"scope": "user", "installPath": path, "version": "?"}]),
        )
    });
    let plugins: serde_json::Map<_, _> = entries.collect();
    computer.write(
        &format!("{folder}/installed_plugins.json"),
        json!({"version": 2, "plugins": plugins}).to_string(),
    );
}

#[test]
fn skills_are_found_at_any_depth_with_their_source() {
    let computer = with_skills(&[
        ".claude/skills/mine",
        ".claude/skills/kitchen/hot/tea",
        ".claude/skills/kitchen/hot/tea/more/milk",
        ".claude/skills/synced/org-1_user-2/report",
        ".claude/skills/logs",
        ".claude/skills/logs/deep",
        ".claude/skills/.trash/old",
        ".claude/skills/node_modules/x",
        ".claude/plugins/synced/org-1_user-2/office/skills/letter",
        ".claude/plugins/cache/market/garden/1.9.0/skills/plants",
        ".claude/plugins/cache/market/garden/1.10.0/skills/plants",
        ".claude/plugins/cache/market/garden/1.10.0/skills/water/cold",
        ".claude/plugins/cache/market/garden/1.10.0/examples/other",
        ".claude/plugins/marketplaces/market/plugins/shop/skills/shop",
        ".claude/projects/tea/skills/x",
        ".claude/backups/skills/x",
    ]);
    assert_eq!(
        computer.sources(ID),
        [
            "own: skill tea: SKILL.md, more/milk/SKILL.md",
            "own: skill milk: SKILL.md",
            // Folders with this name stay closed, but it can be the name of a skill.
            "own: skill logs: SKILL.md, deep/SKILL.md",
            "own: skill mine: SKILL.md",
            "account: skill report: SKILL.md",
            "account: skill letter: SKILL.md",
            "plugin garden: skill plants: SKILL.md",
            "plugin garden: skill cold: SKILL.md",
        ]
    );
    let origins: Vec<_> = computer.find(ID).into_iter().map(|f| f.origin).collect();
    assert!(origins[6].ends_with("1.10.0/skills/plants"));
}

#[test]
fn only_installed_plugins_count() {
    let skill = |version: &str| format!(".claude/plugins/cache/market/garden/{version}/skills/x");
    let (old, new) = (skill("1.0.0"), skill("2.0.0"));
    let computer = with_skills(&[
        &old,
        &new,
        ".claude/plugins/cache/market/gone/1.0.0/skills/y",
    ]);
    let version = |computer: &Computer| -> Vec<bool> {
        let found = computer.find(ID).into_iter();
        found
            .map(|found| found.origin == computer.path(&old))
            .collect()
    };
    let folder = ".claude/plugins";
    install(&computer, folder, &["cache/market/garden/1.0.0"]);
    assert_eq!(version(&computer), [true]);
    // The same plugin for all work and for one project.
    let both = ["cache/market/garden/1.0.0", "cache/market/garden/2.0.0"];
    install(&computer, folder, &both);
    assert_eq!(version(&computer), [false]);
    // Everything was removed, and only the files are still there.
    install(&computer, folder, &[]);
    assert_eq!(version(&computer), [false; 0]);
    // A list in another format says nothing, so the newest of each plugin counts.
    for text in ["", "[", "{}", "{\"plugins\": {\"garden\": 3}}", "7"] {
        computer.write(&format!("{folder}/installed_plugins.json"), text);
        assert_eq!(version(&computer), [false, false], "{text}");
    }
}

/// The list could name any folder.
#[test]
fn the_list_of_plugins_can_not_lead_elsewhere() {
    let computer = with_skills(&[
        "private/skills/diary",
        ".claude/plugins/marketplaces/market/skills/shop",
        ".claude/plugins/marketplaces/market/plugins/tools/skills/hammer",
    ]);
    link_folder(
        &computer.path("private"),
        &computer.path(".claude/plugins/marketplaces/linked"),
    );
    for path in [
        "../../private",
        "marketplaces/../../../private",
        "marketplaces/linked",
        "marketplaces",
        "",
        "missing/x",
    ] {
        install(&computer, ".claude/plugins", &[path]);
        assert_eq!(computer.found(ID), [""; 0], "{path}");
    }
    // Some plugins stay where they were downloaded.
    install(
        &computer,
        ".claude/plugins",
        &["marketplaces/market/plugins/tools"],
    );
    assert_eq!(
        computer.sources(ID),
        ["plugin tools: skill hammer: SKILL.md"]
    );
}

#[test]
fn a_moved_folder_with_plugins_is_found() {
    let mut computer = with_skills(&[
        ".claude/plugins/cache/market/old/1.0.0/skills/old",
        "elsewhere/cache/market/garden/1.0.0/skills/plants",
        "elsewhere/synced/me/office/skills/letter",
    ]);
    let folder = computer.path("elsewhere").to_str().unwrap().to_owned();
    let var = "CLAUDE_CODE_PLUGIN_CACHE_DIR".to_owned();
    computer.machine.vars.insert(var.clone(), folder);
    let moved = [
        "account: skill letter: SKILL.md",
        "plugin garden: skill plants: SKILL.md",
    ];
    assert_eq!(computer.sources(ID), moved);
    install(&computer, "elsewhere", &["cache/market/garden/1.0.0"]);
    assert_eq!(computer.sources(ID), moved);
    computer.machine.vars.insert(var, "../elsewhere".into());
    assert_eq!(computer.sources(ID), ["plugin old: skill old: SKILL.md"]);
}

#[test]
fn other_agents_have_plugins_too() {
    let computer = with_skills(&[
        ".copilot/skills/group/mine",
        ".copilot/installed-plugins/market/garden/skills/plants",
        ".copilot/installed-plugins/_direct/single",
        ".copilot/installed-plugins/stray",
        ".gemini/config/skills/a",
        ".gemini/config/plugins/garden/skills/plants",
        ".gemini/skills/b",
        ".gemini/antigravity-cli/skills/deep/c",
        ".gemini/antigravity-cli/builtin/skills/d",
        ".gemini/antigravity/skills/e",
        ".codex/skills/.system/built-in",
        ".codex/skills/f",
        ".grok/skills/g",
        ".grok/bundled/skills/h",
        ".grok/plugins/garden/skills/plants",
    ]);
    for (id, expected) in [
        (
            "copilot",
            &[
                "own: skill mine: SKILL.md",
                "plugin single: skill single: SKILL.md",
                "plugin garden: skill plants: SKILL.md",
            ][..],
        ),
        (
            "antigravity",
            &[
                "own: skill a: SKILL.md",
                "own: skill c: SKILL.md",
                "own: skill b: SKILL.md",
                "plugin garden: skill plants: SKILL.md",
            ],
        ),
        ("codex", &["own: skill f: SKILL.md"]),
        (
            "grok",
            &[
                "own: skill g: SKILL.md",
                "plugin garden: skill plants: SKILL.md",
            ],
        ),
    ] {
        assert_eq!(computer.sources(id), expected, "{id}");
    }
}

/// Whatever the person brings in from an agent goes to all agents, but not back to this one.
#[test]
fn an_agent_gets_nothing_that_it_already_has() {
    for (id, places) in [
        (
            ID,
            &[
                ".claude/skills/group/tea",
                ".claude/skills/synced/me/tea",
                ".claude/plugins/synced/me/office/skills/tea",
                ".claude/plugins/cache/market/garden/1.0.0/skills/tea",
            ][..],
        ),
        ("copilot", &[".copilot/installed-plugins/m/p/skills/tea"]),
        (
            "antigravity",
            &[".gemini/skills/tea", ".gemini/config/plugins/p/skills/tea"],
        ),
        (CUSTOM, &["my otter/a/tea", "my otter/plugins/p/tea"]),
    ] {
        for place in places {
            let mut computer = with_skills(&[place]);
            let before = computer.tree();
            let mut wanted = nothing();
            for found in computer.find(id) {
                if let FoundItem::Skill(skill) = found.what {
                    wanted.skills.push(skill);
                }
            }
            assert_eq!(wanted.skills.len(), 1, "{place}");
            assert_eq!(computer.connect(id, &wanted), [""; 0], "{place}");
            assert!(computer.record(id).files.is_empty(), "{place}");

            // Another text is worth a note.
            wanted.skills = vec![skill("tea", "Something else.")];
            let notes = computer.connect(id, &wanted);
            assert_eq!(notes.len(), 1, "{place}");
            assert!(notes[0].starts_with("There is already a skill \"tea\" for "));
            computer.disconnect(id);
            check_same(&computer.tree(), &before);
        }
    }
}

/// The person has a skill, and a plugin has another one with the same name. The brain knows the one
/// or the other. Either way, the agent has it already, and there is nothing to say.
#[test]
fn one_of_two_with_the_same_name_is_enough() {
    for own in [".claude/skills/tea", ".claude/skills/group/tea"] {
        let plugin = ".claude/plugins/cache/market/garden/1.0.0/skills/tea";
        let mut computer = with_skills(&[own, plugin]);
        let found = computer.find(ID);
        assert_eq!(found.len(), 2);
        for one in found {
            let FoundItem::Skill(skill) = one.what else {
                panic!("{one:?}");
            };
            let mut wanted = nothing();
            wanted.skills.push(skill);
            assert_eq!(computer.connect(ID, &wanted), [""; 0], "{own}");
            assert!(computer.record(ID).files.is_empty());
        }
    }
}

/// A skill that Mytopus copies can have another one in it. That is no reason to take a third one
/// away and bring it back again and again.
#[test]
fn a_skill_in_one_of_ours_is_not_in_the_way() {
    for id in [ID, "codex", "hermes", CUSTOM] {
        let mut computer = Computer::new();
        let mut wanted = nothing();
        let mut large = skill("kitchen", "Cook.");
        let inner = skill("tea", "Another tea.").files.remove("SKILL.md");
        large
            .files
            .insert("more/tea/SKILL.md".into(), inner.unwrap());
        wanted.skills = vec![large, skill("tea", "Make tea.")];
        assert_eq!(computer.connect(id, &wanted), [""; 0]);
        assert_eq!(computer.record(id).files.len(), 5, "{id}");
        assert_eq!(computer.found(id), [""; 0], "{id}");
        computer.disconnect(id);
        check_same(&computer.tree(), &Tree::new());
    }
}

#[test]
fn a_skill_that_needs_its_plugin_is_still_found() {
    let computer = with_skills(&[".claude/plugins/cache/market/garden/1.0.0/skills/plants"]);
    computer.write(
        ".claude/plugins/cache/market/garden/1.0.0/skills/plants/run.sh",
        "\"${CLAUDE_PLUGIN_ROOT}/tools/water\"",
    );
    let found = computer.find(ID).remove(0);
    assert_eq!(found.from, Source::Plugin("garden".into()));
    let FoundItem::Skill(skill) = found.what else {
        panic!("{found:?}");
    };
    assert!(needs_its_plugin(&skill));
}

#[test]
fn nothing_behind_a_link_is_found() {
    let computer = with_skills(&[
        ".claude/skills/mine",
        ".claude/plugins/cache/market/x",
        ".copilot/x",
        ".gemini/x",
    ]);
    let secret = computer.outside("secret");
    fs::create_dir_all(secret.join("1.0.0/skills/diary")).unwrap();
    fs::write(secret.join("1.0.0/skills/diary/SKILL.md"), "secret").unwrap();
    for name in [
        ".claude/skills/synced",
        ".claude/skills/mine/linked",
        ".claude/plugins/synced",
        ".claude/plugins/cache/market/linked",
        ".claude/plugins/cache/linked",
        ".copilot/installed-plugins",
        ".gemini/skills",
    ] {
        link_folder(&secret, &computer.path(name));
    }
    assert_eq!(computer.found(ID), ["skill mine: SKILL.md"]);
    assert_eq!(computer.found("copilot"), [""; 0]);
    assert_eq!(computer.found("antigravity"), [""; 0]);
}

/// A link to a folder around it would go on forever.
#[test]
fn a_link_in_a_circle_is_no_problem() {
    let mut computer = with_skills(&[".claude/skills/mine", ".agents/skills/mine"]);
    link_folder(
        &computer.path(".claude"),
        &computer.path(".claude/skills/a"),
    );
    link_folder(
        &computer.path(".agents/skills"),
        &computer.path(".agents/skills/a"),
    );
    for id in [ID, "codex"] {
        assert_eq!(computer.connect(id, &wanted()), [""; 0]);
        assert_eq!(computer.found(id), ["skill mine: SKILL.md"]);
        computer.disconnect(id);
    }
}
