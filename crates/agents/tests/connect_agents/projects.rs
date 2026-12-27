//! What lies for an agent in the folder of a project.

use std::fs;

use mytopus_agents::Source;
use mytopus_agents::connectors::all;

use crate::computer::*;

/// What an agent finds in the project, in short lines.
fn found(computer: &Computer, id: &str) -> Vec<String> {
    let project = computer.path("work/tea shop");
    let found = agent(id).find_in_project(&computer.machine, &project);
    for one in &found {
        assert_eq!(one.from, Source::Project(project.clone()));
        assert!(one.origin.starts_with(&project));
    }
    let lines = found.iter().map(with_source);
    lines
        .map(|line| line.replacen("project: ", "", 1))
        .collect()
}

fn project(files: &Files) -> Computer {
    let computer = Computer::new();
    for (name, text) in files {
        computer.write(&format!("work/tea shop/{name}"), text);
    }
    computer
}

#[test]
fn every_agent_has_its_places() {
    let skill = "---\nname: x\n---\n";
    let computer = project(&[
        ("AGENTS.md", "In AGENTS."),
        ("CLAUDE.md", "In CLAUDE."),
        ("CLAUDE.local.md", "Only me."),
        ("GEMINI.md", "In GEMINI."),
        (".claude/CLAUDE.md", "In .claude."),
        (".claude/rules/web/style.md", "Claude rule."),
        (".claude/skills/a/SKILL.md", skill),
        (".claude/skills/a/run.sh", "x"),
        (".claude/commands/team/b.md", "Do b."),
        (".claude/settings.json", "{}"),
        (
            ".agents/rules/one.md",
            "---\ntrigger: always_on\n---\nAgents rule.",
        ),
        (".agents/rules/deep/two.md", "Too deep."),
        (".agents/skills/c/SKILL.md", skill),
        (".github/copilot-instructions.md", "In .github."),
        (".github/instructions/x/y.instructions.md", "GitHub rule."),
        (".github/instructions/z.md", "Something else."),
        (".github/skills/d/SKILL.md", skill),
        (
            ".cursor/rules/x/y.mdc",
            "---\nalwaysApply: true\n---\nCursor rule.",
        ),
        (".cursor/skills/e/SKILL.md", skill),
        (".opencode/skills/f/SKILL.md", skill),
        (".opencode/commands/g.md", "Do g."),
        (".grok/rules/r.md", "Grok rule."),
        (".grok/skills/i/SKILL.md", skill),
        (".grok/commands/j.md", "Do j."),
        ("src/CLAUDE.md", "Deeper."),
        ("src/.claude/skills/h/SKILL.md", skill),
    ]);
    let agents = "instructions In AGENTS.";
    let shared = "skill c: SKILL.md";
    for (id, expected) in [
        (
            "claude-code",
            &[
                "instructions In CLAUDE.",
                "instructions In .claude.",
                "instructions Claude rule.",
                "skill a: SKILL.md, run.sh",
                "skill team-b: SKILL.md",
            ][..],
        ),
        ("claude-desktop", &[]),
        ("codex", &[agents, shared]),
        (
            "cursor",
            &[
                agents,
                "instructions Cursor rule.",
                "skill e: SKILL.md",
                shared,
            ],
        ),
        (
            "copilot",
            &[
                agents,
                "instructions In .github.",
                "instructions GitHub rule.",
                "skill d: SKILL.md",
                shared,
            ],
        ),
        (
            "antigravity",
            &[
                agents,
                "instructions In GEMINI.",
                "instructions Agents rule.",
                shared,
            ],
        ),
        (
            "opencode",
            &[agents, "skill f: SKILL.md", shared, "skill g: SKILL.md"],
        ),
        (
            "grok",
            &[
                agents,
                "instructions In CLAUDE.",
                "instructions Grok rule.",
                "skill i: SKILL.md",
                shared,
                "skill a: SKILL.md, run.sh",
                "skill e: SKILL.md",
                "skill j: SKILL.md",
            ],
        ),
        ("hermes", &[agents]),
        ("dsh", &[agents]),
        ("general", &[]),
    ] {
        assert_eq!(found(&computer, id), expected, "{id}");
    }
}

#[test]
fn only_what_says_something_for_all_work_counts() {
    let part = [PART, "\n"].concat();
    for (name, text, says) in [
        ("CLAUDE.md", "@AGENTS.md\n", None),
        ("CLAUDE.md", "\r\n @docs/a.md\r\n\r\n@~/b.md", None),
        ("CLAUDE.md", " \n", None),
        ("CLAUDE.md", &part, None),
        (
            "CLAUDE.md",
            &format!("Be brief.\n\n{part}"),
            Some("Be brief."),
        ),
        ("CLAUDE.md", &format!("@AGENTS.md\n\n{part}"), None),
        (
            "CLAUDE.md",
            "@AGENTS.md\nBe brief.",
            Some("@AGENTS.md\nBe brief."),
        ),
        ("CLAUDE.md", "@ada wrote this.", Some("@ada wrote this.")),
        (".claude/rules/a.md", "---\npaths: ['*.css']\n---\nX", None),
        (".claude/rules/a.md", "---\npaths: ['**']\n---\nX", None),
        (".claude/rules/a.md", "---\ntitle: a\n---\nX", Some("X")),
        (".claude/commands/a.md", "\n", None),
    ] {
        let computer = project(&[(name, text)]);
        let says = says.map(|says| format!("instructions {says}"));
        assert_eq!(
            found(&computer, "claude-code"),
            Vec::from_iter(says),
            "{text}"
        );
    }
    for top in ["globs: '*.css'", "alwaysApply: false"] {
        let text = format!("---\n{top}\n---\nX");
        let computer = project(&[(".cursor/rules/a.mdc", &text)]);
        assert_eq!(found(&computer, "cursor"), [""; 0]);
    }
}

#[test]
fn large_and_broken_files_are_left_out() {
    let computer = project(&[("CLAUDE.md/x", "a folder"), (".claude/skills", "a file")]);
    let place = "work/tea shop/.claude";
    computer.write(&format!("{place}/CLAUDE.md"), vec![b'x'; 2 << 20]);
    computer.write(&format!("{place}/rules/a.md"), b"\xff\xfe");
    computer.write(&format!("{place}/commands/a.md"), b"\xff\xfe");
    computer.write(&format!("{place}/commands/b.md"), vec![b'x'; 2 << 20]);
    assert_eq!(found(&computer, "claude-code"), [""; 0]);
}

#[test]
fn nothing_behind_a_link_is_found() {
    let computer = project(&[("x", "")]);
    let secret = computer.outside("secret");
    for name in ["SKILL.md", "a/SKILL.md", "rules/a.md", "skills/a/SKILL.md"] {
        let path = secret.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "secret").unwrap();
    }
    let place = |name: &str| computer.path(&format!("work/tea shop/{name}"));
    link_file(&secret.join("SKILL.md"), &place("CLAUDE.md"));
    link_folder(&secret, &place(".claude"));
    fs::create_dir_all(place(".cursor/skills")).unwrap();
    link_folder(&secret, &place(".cursor/skills/b"));
    link_folder(&secret, &place(".cursor/rules"));
    link_folder(&secret, &place(".agents"));
    for connector in all() {
        assert_eq!(found(&computer, connector.id()), [""; 0]);
    }
}

/// What is in there is for all work, and some of it can come from Mytopus.
#[test]
fn the_home_folder_is_not_a_project() {
    let mut computer = Computer::with(&[(".claude/CLAUDE.md", "Be brief.")]);
    computer.connect("claude-code", &wanted());
    let home = &computer.machine.home;
    for folder in [home.as_path(), home.parent().unwrap(), "x".as_ref()] {
        let found = agent("claude-code").find_in_project(&computer.machine, folder);
        assert_eq!(found, [], "{}", folder.display());
    }
}
