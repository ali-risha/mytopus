//! Ready-made commands, which other agents get as skills.

use mytopus_agents::{Found, FoundItem, Skill, Source, Wanted};

use crate::computer::*;

fn as_skills(found: Vec<Found>) -> Vec<Skill> {
    let found = found.into_iter().filter(|f| f.from == Source::Command);
    let skills = found.map(|found| match found.what {
        FoundItem::Skill(skill) => skill,
        other => panic!("{other:?}"),
    });
    skills.collect()
}

fn text(skill: &Skill) -> &str {
    std::str::from_utf8(&skill.files["SKILL.md"]).unwrap()
}

#[test]
fn every_agent_with_commands_offers_them() {
    for (id, folder, deep) in [
        ("claude-code", ".claude/commands", true),
        ("codex", ".codex/prompts", false),
        ("grok", ".grok/commands", false),
        ("opencode", ".config/opencode/commands", true),
        (CUSTOM, "my otter/commands", true),
        (CUSTOM, "my otter/prompts", false),
    ] {
        let computer = Computer::new();
        let command = "---\ndescription: Deploy it\n---\nDeploy $ARGUMENTS.";
        computer.write(&format!("{folder}/deploy.md"), command);
        computer.write(&format!("{folder}/team/Clean up.md"), "Clean.");
        computer.write(&format!("{folder}/empty.md"), "---\nmodel: x\n---\n");
        computer.write(&format!("{folder}/notes.txt"), "Something else.");
        let skills = as_skills(computer.find(id));
        let names: Vec<&str> = skills.iter().map(|skill| &*skill.name).collect();
        let expected = ["deploy", "team-clean-up"];
        assert_eq!(names, expected[..1 + usize::from(deep)], "{id}");
        assert_eq!(
            text(&skills[0]),
            "---\nname: \"deploy\"\ndescription: \"Deploy it\"\n---\n\nIn this text, `$ARGUMENTS` \
             stands for what the person wrote after the name of this skill.\n\nDeploy $ARGUMENTS.\n"
        );
        assert_eq!(as_skills(computer.find(id)), skills);
    }
}

/// The brain has a command twice: as a file for this agent, and as a skill for the others.
#[test]
fn an_agent_does_not_get_its_own_command_as_a_skill() {
    let old = Computer::with(&[(".claude/commands/team/deploy.md", "Deploy it.\r\n")]);
    let mut brain = nothing();
    for found in old.find("claude-code") {
        match found.what {
            FoundItem::File { name, data } => drop(brain.files.insert(name, data)),
            FoundItem::Skill(skill) => brain.skills.push(skill),
            _ => {}
        }
    }
    assert_eq!((brain.files.len(), brain.skills.len()), (1, 1));

    // On a new computer, both come from the brain.
    let mut computer = Computer::new();
    for _ in 0..2 {
        assert_eq!(computer.connect("claude-code", &brain), [""; 0]);
        assert!(computer.has(".claude/commands/team/deploy.md"));
        assert!(!computer.has(".claude/skills"));
        // What Mytopus wrote is not found again, neither as a file nor as a skill.
        assert_eq!(computer.found("claude-code"), [""; 0]);
    }
    computer.connect("codex", &brain);
    assert!(computer.has(".agents/skills/team-deploy/SKILL.md"));

    // The person only wants the skill from now on.
    let only_skill = Wanted {
        files: nothing().files,
        ..brain.clone()
    };
    computer.connect("claude-code", &only_skill);
    assert!(!computer.has(".claude/commands"));
    assert!(computer.has(".claude/skills/team-deploy/SKILL.md"));
    computer.connect("claude-code", &brain);
    assert!(!computer.has(".claude/skills"));

    // The person changed the file, so it stays, and the skill would be a second one.
    computer.write(".claude/commands/team/deploy.md", "My own way.");
    let notes = computer.connect("claude-code", &only_skill);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].starts_with("There is already a command \"team-deploy\" for Claude Code in "));
    assert!(!computer.has(".claude/skills"));
    computer.disconnect("claude-code");
    computer.disconnect("codex");
}
