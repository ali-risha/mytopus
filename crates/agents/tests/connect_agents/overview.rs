//! What the app relies on for all agents alike.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use mytopus_agents::connectors::{all, by_id, hook_output};
use mytopus_agents::{Limits, Record, Setting, Tool, Transport};

use crate::computer::*;

#[test]
fn all_agents_are_known_by_their_id() {
    let ids: Vec<&str> = all().iter().map(|agent| agent.id()).collect();
    assert_eq!(
        ids,
        [
            "claude-code",
            "claude-desktop",
            "codex",
            "cursor",
            "grok",
            "copilot",
            "antigravity",
            "opencode",
            "hermes",
            "dsh",
            "general",
        ]
    );
    for connector in all() {
        let same = by_id(connector.id()).unwrap();
        assert_eq!(same.name(), connector.name());
    }
    for id in ["", "Codex", "codex ", "mytopus"] {
        assert!(by_id(id).is_none());
    }
}

#[test]
fn an_empty_computer_has_no_agents() {
    let computer = Computer::new();
    for connector in all() {
        let id = connector.id();
        let detected = connector.detect(&computer.machine);
        assert!(!detected.installed, "{id}");
        assert!(detected.folder.unwrap().starts_with(&computer.machine.home));
        for note in detected.notes {
            check_words(&note);
        }
        assert_eq!(computer.found(id), [""; 0], "{id}");
        // There is nothing to remove, and nothing is made just for that.
        let plan = computer.plan_removal(id).unwrap();
        assert_eq!(names(&plan), [""; 0], "{id}");
        assert_eq!(plan.record, Record::default());
    }
    assert!(computer.tree().is_empty());
}

#[test]
fn installed_agents_are_seen() {
    for (id, sign) in [
        ("claude-code", ".claude.json"),
        ("claude-code", ".claude/history.jsonl"),
        ("codex", ".codex/config.toml"),
        ("cursor", ".cursor/x"),
        ("grok", ".grok/x"),
        ("copilot", ".copilot/x"),
        ("antigravity", ".gemini/antigravity/x"),
        ("antigravity", ".gemini/config/x"),
        ("opencode", ".config/opencode/x"),
        ("opencode", ".local/share/opencode/x"),
        ("dsh", ".dsh/x"),
        ("general", ".agents/x"),
    ] {
        let computer = Computer::with(&[(sign, "")]);
        for connector in all() {
            let is_installed = connector.detect(&computer.machine).installed;
            assert_eq!(is_installed, connector.id() == id, "{sign}");
        }
    }
    // Another program of the same company.
    let computer = Computer::with(&[(".gemini/settings.json", "{}")]);
    assert!(!agent("antigravity").detect(&computer.machine).installed);
    // The app Grok Build keeps its chats in the folder of the program for the terminal.
    let computer = Computer::with(&[(".grok/agent-host-daemon/x/store.db", "")]);
    assert!(!agent("grok").detect(&computer.machine).installed);
    computer.write(".grok/config.toml", "");
    assert!(agent("grok").detect(&computer.machine).installed);
}

#[test]
fn moved_folders_are_found() {
    for (id, var, file) in [
        ("claude-code", "CLAUDE_CONFIG_DIR", "CLAUDE.md"),
        ("codex", "CODEX_HOME", "AGENTS.md"),
        ("copilot", "COPILOT_HOME", "copilot-instructions.md"),
        ("hermes", "HERMES_HOME", "config.yaml"),
        ("dsh", "DSH_HOME", "AGENTS.md"),
        ("grok", "GROK_HOME", "rules/mytopus.md"),
        ("opencode", "XDG_CONFIG_HOME", "opencode/AGENTS.md"),
    ] {
        let mut computer = Computer::new();
        let folder = computer.path("somewhere else");
        let vars = &mut computer.machine.vars;
        vars.insert(var.into(), folder.to_str().unwrap().into());
        computer.connect(id, &wanted());
        assert!(folder.join(file).is_file(), "{id}");
        computer.disconnect(id);
        assert!(computer.tree().is_empty(), "{id}");

        // Something that is not a full path would depend on where Mytopus was started.
        computer.machine.vars.insert(var.into(), "../x".into());
        let detected = agent(id).detect(&computer.machine).folder.unwrap();
        assert!(detected.starts_with(&computer.machine.home), "{id}");
    }
}

#[test]
fn texts_up_to_the_limit_have_room() {
    for connector in all() {
        let Limits { bytes, lines } = connector.limits();
        let mut wanted = nothing();
        wanted.text = "語".repeat(bytes / 3);
        let mut computer = Computer::new();
        let notes = computer.connect(connector.id(), &wanted);
        if connector.id() == "hermes" {
            assert_eq!(notes.len(), 1);
        } else {
            assert_eq!(notes, [""; 0], "{}", connector.id());
        }
        assert_eq!(bytes == 0, lines == 0);
    }
}

/// Logins never belong into the brain, but somebody may have typed one into a shared tool by hand.
/// Even then, no agent gets it into its files.
#[test]
fn no_login_lands_in_a_file() {
    let secret = login(7);
    let named = |value: &str| BTreeMap::from([("X".to_owned(), Setting::Plain(value.to_owned()))]);
    let local = |command: &str, arg: &str, value: &str| Transport::Stdio {
        command: command.to_owned(),
        args: vec!["--x".to_owned(), arg.to_owned()],
        env: named(value),
    };
    let web = |url: &str, value: &str| Transport::Http {
        url: url.to_owned(),
        headers: named(value),
    };
    let places = [
        local(&format!("run {secret}"), "1", "1"),
        local("run", &secret, "1"),
        local(
            "run",
            &format!("--header=Authorization: Bearer {secret}"),
            "1",
        ),
        local("run", "1", &secret),
        web(&format!("https://me:{secret}@a.example/x"), "1"),
        web(&format!("https://a.example/x?key={secret}"), "1"),
        web("https://a.example/x", &secret),
    ];
    let mut wanted = nothing();
    let tools = places.iter().enumerate().map(|(number, transport)| Tool {
        name: format!("tool-{number}"),
        transport: transport.clone(),
    });
    wanted.tools = tools.collect();
    for connector in all() {
        let id = connector.id();
        let mut computer = Computer::new();
        let mut written = computer.connect(id, &wanted).concat();
        for data in computer.tree().values().flatten() {
            written.push_str(&String::from_utf8_lossy(data));
        }
        let record = computer.record(id);
        written.push_str(&serde_json::to_string(&record).unwrap());
        assert!(!written.contains(&secret), "{id}");
        if !record.tools.is_empty() {
            // Each of them works all the same, because Mytopus starts it.
            assert_eq!(record.tools.len(), 1 + places.len(), "{id}");
            assert_eq!(written.matches("run-tool").count(), 2 * places.len());
        }
    }
}

#[test]
fn the_start_note_has_the_form_that_each_agent_reads() {
    let text = "Open tasks:\n- \"Tea\" for Zoë 😀";
    let json = r#""Open tasks:\n- \"Tea\" for Zoë 😀""#;
    let like_claude = format!(
        r#"{{"hookSpecificOutput":{{"hookEventName":"SessionStart","additionalContext":{json}}}}}"#
    );
    for (id, expected) in [
        ("claude-code", Some(like_claude.clone())),
        ("codex", Some(like_claude)),
        (
            "copilot",
            Some(format!(r#"{{"additionalContext":{json}}}"#)),
        ),
        (
            "cursor",
            Some(format!(r#"{{"additional_context":{json}}}"#)),
        ),
        (
            "antigravity",
            Some(format!(
                r#"{{"injectSteps":[{{"systemMessage":{{"systemMessage":{json}}}}}]}}"#
            )),
        ),
        ("claude-desktop", None),
        ("opencode", None),
        ("hermes", None),
        ("dsh", None),
        ("grok", None),
        ("general", None),
        ("unknown", None),
    ] {
        assert_eq!(hook_output(id, text), expected, "{id}");
        // Without anything to say, the answer is still one that the agent can read.
        let empty = expected.map(|_| "{}".to_owned());
        assert_eq!(hook_output(id, " \n"), empty, "{id}");
    }
    let long = hook_output("codex", &"- a task\n".repeat(5_000)).unwrap();
    assert!(long.len() < 12_000 && long.ends_with("- a task\"}}"));
}

/// The app looks through all agents at every refresh.
#[test]
fn looking_through_a_large_computer_is_quick() {
    let computer = Computer::new();
    for project in 0..40 {
        let memory = format!(".claude/projects/project-{project}/memory");
        for number in 0..10 {
            let text = format!("---\ndescription: Fact {number}\n---\nIn project {project}.\n");
            computer.write(&format!("{memory}/{number}.md"), text);
        }
        computer.write(
            &format!(".claude/projects/project-{project}/chat.jsonl"),
            "x".repeat(200_000),
        );
        let skill = format!(".claude/skills/skill-{project}");
        computer.write(&format!("{skill}/SKILL.md"), "---\nname: x\n---\n");
        computer.write(&format!("{skill}/data.bin"), vec![0; 100_000]);
    }
    // Windows can take half a minute to open files that an unknown program, such as this test, has
    // just written, whoever reads them. So the first look does not count.
    assert_eq!(computer.find("claude-code").len(), 40 * 10 + 40);
    let look = |_| {
        let start = Instant::now();
        computer.find("claude-code");
        start.elapsed()
    };
    // The fastest one, because the computer may be busy with something else for a moment.
    let time = (0..3).map(look).min().unwrap();
    assert!(time < Duration::from_secs(10), "{time:?}");
}

/// Mytopus looks for something new every minute. People have thousands of old chats, and hundreds of
/// skills in their plugins.
#[test]
fn looking_again_and_again_is_cheap() {
    let computer = Computer::new();
    for number in 0..200 {
        let plugin = number / 10;
        let skill = format!("plugins/cache/market/p{plugin}/1.0.0/skills/skill-{number}");
        for folder in [".claude", "my otter"] {
            let text = "Make tea.\n".repeat(400);
            let text = format!("---\nname: skill-{number}\ndescription: x\n---\n{text}");
            computer.write(&format!("{folder}/{skill}/SKILL.md"), text);
            computer.write(&format!("{folder}/{skill}/scripts/run.py"), "print()");
            computer.write(&format!("{folder}/{skill}/more/cups.md"), "Two.");
        }
    }
    for number in 0..2_000 {
        let project = number / 100;
        let name = format!(".claude/projects/project-{project}/{number}.jsonl");
        computer.write(&name, "{}");
    }
    let old = computer.path(".claude/projects");
    // The custom agent keeps its plugins under another name, because a cache is never looked at.
    let plugins = computer.path("my otter/plugins");
    std::fs::rename(plugins.join("cache"), plugins.join("all")).unwrap();
    for id in ["claude-code", CUSTOM] {
        if id == CUSTOM {
            std::fs::rename(&old, computer.path("my otter/everything")).unwrap();
        }
        assert_eq!(computer.find(id).len(), 200, "{id}");
        let look = |_| {
            let start = Instant::now();
            computer.find(id);
            start.elapsed()
        };
        let time = (0..3).map(look).min().unwrap();
        assert!(time < Duration::from_secs(5), "{id}: {time:?}");
    }
}

/// One bad file must not hide everything else.
#[test]
fn what_can_not_be_read_is_skipped() {
    let computer = Computer::with(&[
        (".codex/config.toml", "[broken"),
        (".codex/AGENTS.md", "Be brief."),
        (".codex/memories/MEMORY.md", "Likes tea."),
        (".agents/skills/good/SKILL.md", "---\nname: good\n---\n"),
        (".agents/skills/bad/SKILL.md", "---\nname: [\n---\n"),
        (".agents/.mytopus.json", "{"),
        (".codex/prompts/x.md/y", "a folder that looks like a file"),
        (".codex/agents/x.toml", "x"),
    ]);
    computer.write(".codex/AGENTS.override.md", b"\xff\xfe\0");
    computer.write(".codex/agents/huge.toml", vec![b' '; 3 * 1024 * 1024]);
    assert_eq!(
        computer.found("codex"),
        [
            "instructions Be brief.",
            "fact Likes tea.: Likes tea.",
            "skill bad: SKILL.md",
            "skill good: SKILL.md",
            "file agents/x.toml",
        ]
    );
}
