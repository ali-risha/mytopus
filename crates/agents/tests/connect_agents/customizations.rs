//! Files that only one agent understands, such as key bindings, on their way to a new computer.

use std::collections::BTreeMap;

use mytopus_agents::connectors::all;
use mytopus_agents::{FoundItem, Wanted};

use crate::computer::*;

const ID: &str = "claude-code";
const FILE: &str = ".claude/commands/team/deploy.md";
/// A command is there twice: as it is, and as a skill for other agents.
const FOUND: [&str; 2] = [
    "file commands/team/deploy.md",
    "skill team-deploy: SKILL.md",
];

fn with_files(files: &[(&str, &str)]) -> Wanted {
    let files = files.iter();
    Wanted {
        files: files
            .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()))
            .collect(),
        ..nothing()
    }
}

fn deploy(text: &str) -> Wanted {
    with_files(&[("commands/team/deploy.md", text)])
}

#[test]
fn a_new_file_comes_changes_and_goes() {
    let mut computer = Computer::new();
    computer.connect(ID, &nothing());
    let before = computer.tree();
    assert_eq!(computer.connect(ID, &deploy("Deploy it.")), [""; 0]);
    assert_eq!(computer.read(FILE), "Deploy it.");
    // What Mytopus wrote is not found again.
    assert_eq!(computer.found(ID), [""; 0]);
    assert_eq!(computer.connect(ID, &deploy("Deploy it twice.")), [""; 0]);
    assert_eq!(computer.read(FILE), "Deploy it twice.");
    // It is not wanted any more, and its folders neither.
    assert_eq!(computer.connect(ID, &nothing()), [""; 0]);
    check_same(&computer.tree(), &before);

    computer.connect(ID, &deploy("Deploy it."));
    computer.disconnect(ID);
    check_same(&computer.tree(), &Tree::new());
}

#[test]
fn a_file_of_the_person_stays_as_it_is() {
    let mut computer = Computer::with(&[(FILE, "My own way.")]);
    let before = computer.tree();
    let notes = computer.connect(ID, &deploy("Deploy it."));
    assert_eq!(
        notes,
        [
            "There is already something different in the place of the file \
             \"commands/team/deploy.md\" in Claude Code. It stays as it is."
        ]
    );
    assert!(computer.record(ID).files.is_empty());
    assert_eq!(computer.found(ID), FOUND);
    computer.disconnect(ID);
    check_same(&computer.tree(), &before);
}

#[test]
fn an_identical_file_is_not_claimed() {
    let mut computer = Computer::with(&[(FILE, "Deploy it.")]);
    let before = computer.tree();
    assert_eq!(computer.connect(ID, &deploy("Deploy it.")), [""; 0]);
    assert!(computer.record(ID).files.is_empty());
    assert_eq!(computer.found(ID), FOUND);
    computer.connect(ID, &nothing());
    computer.disconnect(ID);
    check_same(&computer.tree(), &before);
}

#[test]
fn a_file_that_the_person_changed_afterwards_is_theirs() {
    let mut computer = Computer::new();
    computer.connect(ID, &deploy("Deploy it."));
    computer.write(FILE, "My own way.");
    assert_eq!(computer.found(ID), FOUND);
    let title = "the file \"commands/team/deploy.md\"";
    for wanted in [deploy("Deploy it."), deploy("Deploy it twice.")] {
        let note = format!("You changed {title} in Claude Code, so Mytopus leaves it as it is.");
        assert_eq!(computer.connect(ID, &wanted), [note]);
    }
    let note = format!("You changed {title} in Claude Code, so it stays.");
    assert_eq!(computer.disconnect(ID), [note]);
    assert_eq!(computer.read(FILE), "My own way.");
}

#[test]
fn a_deleted_file_comes_back() {
    let mut computer = Computer::new();
    computer.connect(ID, &deploy("Deploy it."));
    std::fs::remove_file(computer.path(FILE)).unwrap();
    computer.connect(ID, &deploy("Deploy it."));
    assert_eq!(computer.read(FILE), "Deploy it.");
}

/// Only files that `find` could have returned. Everything else could take over the agent.
#[test]
fn no_other_file_is_written() {
    let bad = [
        "settings.json",
        "CLAUDE.md",
        ".credentials.json",
        "hooks/run.sh",
        "plugins/x.js",
        "skills/x/SKILL.md",
        "commands/run.sh",
        "commands/.hidden.md",
        "commands/nul.md",
        "commands/x.md ",
        "commands/a:b.md",
        "commands//x.md",
        "commands/./x.md",
        "Commands/x.md",
        "../.bashrc",
        "../commands/x.md",
        "commands/../../x.md",
        "commands\\..\\..\\x.md",
        "/commands/x.md",
        "C:/commands/x.md",
        "~/commands/x.md",
        "",
        "commands/a\u{202e}b.md",
        "commands/\0.md",
    ];
    let mut computer = Computer::new();
    computer.connect(ID, &nothing());
    let before = computer.tree();
    for name in bad {
        let notes = computer.connect(ID, &with_files(&[(name, "x")]));
        assert_eq!(notes.len(), 1, "{name:?}");
        assert!(notes[0].starts_with("The file \""), "{}", notes[0]);
        assert!(notes[0].contains("was left out: "), "{}", notes[0]);
        check_same(&computer.tree(), &before);
    }
    // Windows and Mac see one file here.
    let twice = with_files(&[("commands/X.md", "1"), ("commands/x.md", "2")]);
    assert_eq!(computer.connect(ID, &twice).len(), 1);
    // More than any person writes.
    let mut large = nothing();
    let data = vec![b'x'; 2 * 1024 * 1024];
    large.files.insert("commands/x.md".to_owned(), data);
    assert_eq!(computer.connect(ID, &large).len(), 1);
}

/// The record says that we wrote a file, but it is one that we never write.
#[test]
fn a_damaged_record_does_no_harm() {
    let mut computer = Computer::with(&[(".claude/settings.json", "{}"), (".ssh/key", "x")]);
    computer.connect(ID, &nothing());
    let before = computer.tree();
    let mut record = computer.record(ID);
    for name in [".claude/settings.json", ".ssh/key", ".claude/../.ssh/key"] {
        let hash = match name {
            // SHA-256 of `{}` and of `x`.
            ".claude/settings.json" => {
                "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
            }
            _ => "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881",
        };
        record.files.insert(computer.path(name), hash.to_owned());
    }
    let machine = &computer.machine;
    let plan = agent(ID).plan(machine, &nothing(), &record).unwrap();
    assert_eq!(names(&plan), [""; 0]);
    let plan = agent(ID).plan_removal(machine, &record).unwrap();
    assert_eq!(names(&plan), [".claude.json"]);
    check_same(&computer.tree(), &before);
}

#[test]
fn agents_without_such_files_say_so_once() {
    let files = with_files(&[("commands/x.md", "x"), ("y.json", "y")]).files;
    for connector in all() {
        let id = connector.id();
        let computer = Computer::new();
        let plan = |files: &BTreeMap<String, Vec<u8>>| {
            let files = files.clone();
            let wanted = Wanted { files, ..nothing() };
            let notes = computer.plan(id, &wanted).unwrap().notes;
            notes
                .into_iter()
                .filter(|note| note.contains("key bindings"))
                .count()
        };
        let has_none = matches!(id, "claude-desktop" | "dsh" | "general");
        assert_eq!(plan(&files), usize::from(has_none), "{id}");
        assert_eq!(plan(&BTreeMap::new()), 0, "{id}");
    }
}

/// Whatever `find` returns can be written on another computer.
#[test]
fn customizations_move_to_a_new_computer() {
    let hermes = if cfg!(windows) {
        "AppData/Local/hermes"
    } else {
        ".hermes"
    };
    for (id, folder, files) in [
        (
            "claude-code",
            ".claude",
            &[
                "agents/team/tester.md",
                "commands/deploy.md",
                "output-styles/brief.md",
                "workflows/release.js",
                "themes/night ü.json",
                "keybindings.json",
            ][..],
        ),
        ("codex", ".codex", &["agents/tester.toml", "prompts/x.md"]),
        ("cursor", ".cursor", &["agents/tester.md"]),
        ("grok", ".grok", &["agents/tester.md", "commands/x.md"]),
        ("copilot", ".copilot", &["agents/tester.agent.md"]),
        (
            "antigravity",
            ".gemini/config",
            &["agents/a.md", "agents/b/agent.md"],
        ),
        (
            "opencode",
            ".config/opencode",
            &["agents/a.md", "commands/b/c.md", "themes/d.json"],
        ),
        ("hermes", hermes, &["skins/night.yaml"]),
    ] {
        let old = Computer::new();
        for name in files {
            old.write(&format!("{folder}/{name}"), format!("{name} in {id}"));
        }
        let mut wanted = nothing();
        for found in old.find(id) {
            if let FoundItem::File { name, data } = found.what {
                wanted.files.insert(name, data);
            }
        }
        assert_eq!(wanted.files.len(), files.len(), "{id}");
        let mut new = Computer::new();
        let notes = new.connect(id, &wanted);
        assert!(!notes.iter().any(|note| note.contains("The file")));
        for name in files {
            let text = new.read(&format!("{folder}/{name}"));
            assert_eq!(text, format!("{name} in {id}"));
        }
        new.disconnect(id);
        assert!(new.tree().is_empty(), "{id}");
    }
}
