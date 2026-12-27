//! An agent that Mytopus does not know, in a folder that the person chose.

use std::fs;
use std::path::PathBuf;

use mytopus_agents::connectors::{all, custom};

use crate::computer::*;

#[test]
fn it_is_there_if_its_folder_is() {
    let computer = Computer::new();
    let look = || computer.agent(CUSTOM).detect(&computer.machine);
    assert!(!look().installed);
    computer.write("my otter", "a file");
    assert!(!look().installed);
    fs::remove_file(computer.path("my otter")).unwrap();
    computer.write("my otter/x", "");
    let detected = look();
    assert!(detected.installed);
    assert_eq!(detected.folder, Some(computer.path("my otter")));
    assert_eq!(detected.notes.len(), 1);
    check_words(&detected.notes[0]);
    // It is none of the agents that everybody can have.
    assert!(all().iter().all(|agent| agent.id() != CUSTOM));
}

#[test]
fn every_agent_keeps_its_own_name_and_folder() {
    let computer = Computer::with(&[("a/AGENTS.md", "In a."), ("b/AGENTS.md", "In b.")]);
    let make = |id: &str, name: &str, folder: &str| custom(id, name, computer.path(folder));
    let (one, two) = (make("one", "Ötter", "a"), make("two", "Ötter", "b"));
    let renamed = make("one", "Seal", "b");
    assert_eq!((one.id(), one.name()), ("one", "Ötter"));
    assert_eq!((two.id(), two.name()), ("two", "Ötter"));
    assert_eq!((renamed.id(), renamed.name()), ("one", "Seal"));
    // The app asks often, and that must not take more and more memory.
    let again = make("one", "Ötter", "b");
    assert_eq!(again.id().as_ptr(), one.id().as_ptr());
    let origin = |agent: &dyn mytopus_agents::Connector| -> Vec<PathBuf> {
        let found = agent.find(&computer.machine, &Default::default());
        found.unwrap().into_iter().map(|f| f.origin).collect()
    };
    assert_eq!(origin(&*one), [computer.path("a/AGENTS.md")]);
    assert_eq!(origin(&*again), [computer.path("b/AGENTS.md")]);
}

#[test]
fn only_the_text_and_the_skills_are_written() {
    check_agent(
        CUSTOM,
        &[
            ("my otter/CLAUDE.md", "# Mine\n\nBe brief.\n"),
            ("my otter/config.json", "{\"mcpServers\": {}}\n"),
            ("my otter/skills/mine/SKILL.md", "---\nname: mine\n---\n"),
        ],
        &[(
            "my otter/CLAUDE.md",
            "Be brief.\n",
            &["\n", PART, "\n"].concat(),
        )],
        &[],
        &[("my otter/CLAUDE.md", "Be brief.", "Be very brief.")],
    );
    check_new(CUSTOM, &[("my otter/AGENTS.md", &[PART, "\n"].concat())]);

    let mut computer = Computer::new();
    computer.connect(CUSTOM, &wanted());
    let names: Vec<String> = computer.tree().into_keys().collect();
    assert_eq!(
        names,
        [
            "my otter",
            "my otter/AGENTS.md",
            "my otter/skills",
            "my otter/skills/tea-time",
            "my otter/skills/tea-time/SKILL.md",
            "my otter/skills/tea-time/scripts",
            "my otter/skills/tea-time/scripts/run it.py",
        ]
    );
    assert!(computer.record(CUSTOM).tools.is_empty());
    assert_eq!(computer.found(CUSTOM), [""; 0]);
}

#[test]
fn the_first_file_that_is_there_gets_the_text() {
    for (files, chosen) in [
        (&["GEMINI.md", "RULES.md"][..], "GEMINI.md"),
        (&["instructions.md"], "instructions.md"),
        (&["CLAUDE.md", "AGENTS.md"], "AGENTS.md"),
        (&["README.md", "SOUL.md"], "AGENTS.md"),
    ] {
        // Also an empty one: the agent may look just there.
        for text in ["Mine.", ""] {
            let mut computer = Computer::new();
            for name in files {
                computer.write(&format!("my otter/{name}"), text);
            }
            let before = computer.tree();
            computer.connect(CUSTOM, &wanted());
            for name in files.iter().chain(&[chosen]) {
                let has_part = computer.read(&format!("my otter/{name}")).contains(PART);
                assert_eq!(has_part, *name == chosen, "{files:?}, {name}");
            }
            computer.disconnect(CUSTOM);
            check_same(&computer.tree(), &before);
        }
    }
}

#[test]
fn nothing_is_written_through_a_link() {
    // Many people link one of the files to another one.
    let mut computer = Computer::with(&[("my otter/CLAUDE.md", "Mine.\n")]);
    if link_file(
        &computer.path("my otter/CLAUDE.md"),
        &computer.path("my otter/AGENTS.md"),
    ) {
        assert_eq!(computer.connect(CUSTOM, &wanted()), [""; 0]);
        assert!(computer.read("my otter/CLAUDE.md").contains(PART));
        assert!(computer.path("my otter/AGENTS.md").is_symlink());
        computer.disconnect(CUSTOM);
        assert_eq!(computer.read("my otter/CLAUDE.md"), "Mine.\n");
    }

    let mut computer = Computer::with(&[("my otter/x", ""), ("else/x", "")]);
    for name in ["AGENTS.md", "skills"] {
        let link = computer.path(&format!("my otter/{name}"));
        link_folder(&computer.path("else"), &link);
    }
    let notes = computer.connect(CUSTOM, &wanted());
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes
            .iter()
            .all(|note| note.contains("is a link to another place"))
    );
    let left: Vec<_> = fs::read_dir(computer.path("else")).unwrap().collect();
    assert_eq!(left.len(), 1);

    // The app keeps the real place of the folder. So a link there was made later, by somebody.
    let mut computer = Computer::with(&[("my otter/x", ""), ("real/skills/a/SKILL.md", "x")]);
    computer.connect(CUSTOM, &wanted());
    fs::rename(computer.path("my otter"), computer.path("away")).unwrap();
    link_folder(&computer.path("real"), &computer.path("my otter"));
    let agent = computer.agent(CUSTOM);
    let record = computer.record(CUSTOM);
    assert!(!agent.detect(&computer.machine).installed);
    assert!(agent.find(&computer.machine, &record).is_err());
    assert!(agent.plan(&computer.machine, &wanted(), &record).is_err());
    // The person can still disconnect it.
    let plan = agent.plan_removal(&computer.machine, &record).unwrap();
    assert!(plan.changes.is_empty() && plan.notes[0].contains("is a link"));
    assert!(!computer.has("real/AGENTS.md"));
}

#[test]
fn finds_what_is_in_all_folders() {
    let computer = Computer::new();
    let secret = login(1);
    for (name, text) in [
        ("AGENTS.md", "Be brief."),
        ("CLAUDE.md", "Be kind."),
        ("SOUL.md", "A calm otter."),
        (".cursorrules", "Use tabs."),
        ("a/GEMINI.md", "One deeper."),
        ("a/b/RULES.md", "Two deeper."),
        ("a/b/c/AGENTS.md", "Too deep."),
        ("a/.cursorrules", "Use spaces."),
        ("x.instructions.md", "---\napplyTo: '**'\n---\nFor all."),
        ("y.instructions.md", "---\napplyTo: '*.css'\n---\nFor some."),
        ("skills/tea/SKILL.md", "x"),
        ("skills/tea/AGENTS.md", "In a skill."),
        ("skills/tea/memory/a.md", "In a skill."),
        ("deep/er/coffee/SKILL.md", "x"),
        ("plugins/garden/skills/plants/SKILL.md", "x"),
        ("plugins/garden/CLAUDE.md", "In a plugin."),
        ("plugins/garden/memory/a.md", "In a plugin."),
        ("lib/extensions/pond/SKILL.md", "x"),
        (
            "memory/MEMORY.md",
            "- [Tea](tea.md): green\n\n## Tests\n\nTwice.\n\n## Port\n\n8080\n",
        ),
        ("memory/tea.md", "---\ndescription: Likes tea\n---\nGreen."),
        ("memory/passwords.md", &secret),
        ("memory/api-key.md", &secret),
        ("work/Knowledge/deep/pond.md", "The pond is deep."),
        ("USER.md", "Zoë"),
        ("commands/team/deploy.md", "Deploy it."),
        ("prompts/review.md", "Review it."),
        ("notes.md", "Something else."),
        ("auth.json", &secret),
        (".env", &secret),
        ("secrets/memory/a.md", &secret),
        ("sessions/1/memory/a.md", "A chat."),
        ("history/AGENTS.md", "A chat."),
        ("logs/MEMORY.md", "A log."),
        ("node_modules/x/SKILL.md", "x"),
        (".git/AGENTS.md", "x"),
    ] {
        computer.write(&format!("my otter/{name}"), text);
    }
    assert_eq!(
        computer.sources(CUSTOM),
        [
            "own: instructions Be brief.",
            "own: instructions Be kind.",
            "own: instructions A calm otter.",
            "own: instructions One deeper.",
            "own: instructions Two deeper.",
            "own: instructions For all.",
            "own: instructions Use spaces.",
            "own: instructions Use tabs.",
            "own: fact Zoë: Zoë",
            "own: fact Tests: Twice.",
            "own: fact Port: 8080",
            "own: fact Likes tea: Green.",
            "own: fact The pond is deep.: The pond is deep.",
            "own: skill coffee: SKILL.md",
            "plugin pond: skill pond: SKILL.md",
            "plugin garden: skill plants: SKILL.md",
            "own: skill tea: AGENTS.md, SKILL.md, memory/a.md",
            "command: skill team-deploy: SKILL.md",
            "command: skill review: SKILL.md",
        ]
    );
    let shown = computer.found(CUSTOM);
    let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
    check_found(computer, CUSTOM, &shown);
}
