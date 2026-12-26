//! Links to other places. Mytopus never writes through one, and never looks behind one, except for
//! the agent's own folder: some people keep that in another place.

use std::fs;

use mytopus_agents::AgentError;

use crate::computer::*;

#[test]
fn the_agents_folder_may_be_in_another_place() {
    let mut computer = Computer::new();
    let real = computer.outside("my dotfiles");
    fs::create_dir(&real).unwrap();
    link_folder(&real, &computer.path(".claude"));
    computer.connect("claude-code", &wanted());
    for name in ["CLAUDE.md", "settings.json", "skills/tea-time/SKILL.md"] {
        assert!(real.join(name).is_file(), "{name}");
    }
    computer.connect("claude-code", &wanted_later());
    computer.disconnect("claude-code");
    assert_eq!(fs::read_dir(&real).unwrap().count(), 0);
    assert!(computer.path(".claude").exists());
}

#[test]
fn a_linked_skill_folder_gets_nothing() {
    for (id, folder) in [
        ("claude-code", ".claude/skills"),
        ("claude-code", ".claude/skills/tea-time"),
        ("codex", ".agents/skills"),
        ("codex", ".agents/skills/tea-time"),
    ] {
        let mut computer = Computer::new();
        let real = computer.outside("mine");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("SKILL.md"), "mine").unwrap();
        computer.write(&format!("{folder}-x/y"), "");
        link_folder(&real, &computer.path(folder));

        let notes = computer.connect(id, &wanted());
        assert_eq!(notes.len(), 1, "{folder}: {notes:?}");
        assert!(notes[0].contains("is a link to another place"), "{notes:?}");
        // The rest arrives.
        assert!(!computer.record(id).tools.is_empty());
        computer.connect(id, &wanted_later());
        computer.disconnect(id);
        let left: Vec<_> = fs::read_dir(&real).unwrap().collect();
        assert_eq!(left.len(), 1, "{folder}");
        assert_eq!(fs::read(real.join("SKILL.md")).unwrap(), b"mine");
    }
}

/// The person moves the skills somewhere else after connecting.
#[test]
fn copies_behind_a_new_link_stay() {
    let mut computer = Computer::new();
    computer.connect("claude-code", &wanted());
    let real = computer.outside("mine");
    fs::rename(computer.path(".claude/skills"), &real).unwrap();
    link_folder(&real, &computer.path(".claude/skills"));
    let notes = computer.disconnect("claude-code");
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("did not change any skills there"));
    assert!(real.join("tea-time/SKILL.md").exists());
}

#[test]
fn linked_files_stay_as_they_are() {
    for (id, name, text, stops) in [
        ("claude-code", ".claude/CLAUDE.md", "Be brief.", false),
        ("claude-code", ".claude/settings.json", "{}", false),
        ("claude-code", ".claude.json", "{}", true),
        ("codex", ".codex/hooks.json", "{}", false),
        ("codex", ".codex/config.toml", "", true),
        ("dsh", ".dsh/AGENTS.md", "Be brief.", false),
    ] {
        let mut computer = Computer::new();
        let target = computer.outside("mine");
        let folder = computer.outside("mine too");
        fs::write(&target, text).unwrap();
        fs::create_dir(&folder).unwrap();
        computer.write(&format!("{name}-x"), "");
        if !link_file(&target, &computer.path(name)) {
            // Then a link to a folder has to do. Mytopus treats both the same.
            link_folder(&folder, &computer.path(name));
        }
        match computer.plan(id, &wanted()) {
            // Without the tools, a connection makes no sense.
            Err(AgentError::Link(path)) => {
                assert!(stops, "{name}");
                assert_eq!(path, computer.path(name));
            }
            Err(error) => panic!("{name}: {error}"),
            Ok(_) => {
                assert!(!stops, "{name}");
                let notes = computer.connect(id, &wanted());
                assert_eq!(notes.len(), 1, "{name}: {notes:?}");
                assert!(notes[0].contains("is a link to another place"));
                computer.disconnect(id);
            }
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), text);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert!(computer.path(name).is_symlink());
    }
}

#[test]
fn nothing_behind_a_link_is_found() {
    let computer = Computer::with(&[
        (".claude/skills/mine/SKILL.md", "---\nname: mine\n---\n"),
        (".claude/projects/tea/memory/MEMORY.md", "Likes tea."),
    ]);
    let secret = computer.outside("secret");
    for name in ["SKILL.md", "memory/MEMORY.md", "x.md", "deep/y.md"] {
        let path = secret.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "secret").unwrap();
    }
    for name in [
        "skills/linked",
        "skills/mine/linked",
        "projects/linked",
        "agent-memory",
        "agents",
        "commands",
        "rules",
    ] {
        link_folder(&secret, &computer.path(&format!(".claude/{name}")));
    }
    link_file(&secret.join("x.md"), &computer.path(".claude/CLAUDE.md"));
    assert_eq!(
        computer.found("claude-code"),
        ["fact Likes tea.: Likes tea.", "skill mine: SKILL.md"]
    );
}
