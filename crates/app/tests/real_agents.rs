//! The real agents, each with a made-up home: connected, kept up to date, moved from one to the
//! others, and disconnected, all through the app.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use common::Computer;
use mytopus_agents::connectors::secrets::Ready;
use mytopus_app::Known;
use serde_json::{Value, json};

/// Where an agent keeps its files, below the person's own folder.
struct Files {
    id: &'static str,
    /// The person's own instructions.
    text: Option<&'static str>,
    /// The settings with the tool connections, and what is in there already.
    settings: Option<(&'static str, &'static str)>,
    /// A skill of the person.
    skill: Option<&'static str>,
}

const JSON: &str = r#"{
  "theme": "dark",
  "mcpServers": {
    "own-tool": {"command": "own-program", "args": ["--fast"]}
  }
}
"#;

const HERMES: &str = if cfg!(windows) {
    "AppData/Local/hermes"
} else {
    ".hermes"
};

const CLAUDE_APP: &str = if cfg!(windows) {
    "AppData/Roaming/Claude/claude_desktop_config.json"
} else {
    ".config/Claude/claude_desktop_config.json"
};

fn agents() -> [Files; 11] {
    [
        Files {
            id: "claude-code",
            text: Some(".claude/CLAUDE.md"),
            settings: Some((".claude.json", JSON)),
            skill: Some(".claude/skills/own"),
        },
        Files {
            id: "claude-desktop",
            text: None,
            settings: Some((CLAUDE_APP, JSON)),
            skill: None,
        },
        Files {
            id: "codex",
            text: Some(".codex/AGENTS.md"),
            settings: Some((
                ".codex/config.toml",
                "# My settings\nmodel = \"some-model\"\n\n[mcp_servers.own-tool]\ncommand = \"own-program\" # fast\n",
            )),
            skill: Some(".codex/skills/own"),
        },
        Files {
            id: "cursor",
            text: None,
            settings: Some((
                ".cursor/mcp.json",
                "{\n  // mine\n  \"mcpServers\": {\"own-tool\": {\"command\": \"own-program\"}},\n}\n",
            )),
            skill: Some(".cursor/skills/own"),
        },
        Files {
            id: "grok",
            // Mytopus has a file of its own there.
            text: None,
            settings: Some((
                ".grok/config.toml",
                "# My settings\n[mcp_servers.own-tool]\ncommand = \"own-program\"\n",
            )),
            skill: Some(".grok/skills/own"),
        },
        Files {
            id: "copilot",
            text: Some(".copilot/copilot-instructions.md"),
            settings: Some((".copilot/mcp-config.json", JSON)),
            skill: Some(".copilot/skills/own"),
        },
        Files {
            id: "antigravity",
            text: Some(".gemini/config/AGENTS.md"),
            settings: Some((".gemini/config/mcp_config.json", JSON)),
            skill: Some(".gemini/config/skills/own"),
        },
        Files {
            id: "opencode",
            text: Some(".config/opencode/AGENTS.md"),
            settings: Some((
                ".config/opencode/opencode.jsonc",
                "{\n\t/* mine */ \"mcp\": {\n\t\t\"own-tool\": {\"type\": \"local\", \"command\": [\"own-program\"]}\n\t}\n}",
            )),
            skill: Some(".config/opencode/skills/own"),
        },
        Files {
            id: "hermes",
            text: Some("SOUL.md"),
            settings: Some((
                "config.yaml",
                "# Hermes\nmodel:\n    name: some-model  # good\nmcp_servers:\n    own-tool:\n        command: own-program\n",
            )),
            skill: Some("skills/own"),
        },
        Files {
            id: "dsh",
            text: Some(".dsh/AGENTS.md"),
            settings: Some((".dsh/cordis.patch.yml", "# My changes\n")),
            skill: Some(".dsh/skills/own"),
        },
        Files {
            id: "general",
            text: Some(".agents/AGENTS.md"),
            settings: None,
            skill: Some(".agents/skills/own"),
        },
    ]
}

impl Files {
    fn path(&self, pc: &Computer, name: &str) -> PathBuf {
        let user = pc.dir.path().join("user");
        match self.id {
            "hermes" => user.join(HERMES).join(name),
            _ => user.join(name),
        }
    }

    fn read(&self, pc: &Computer, name: &str) -> String {
        let path = self.path(pc, name);
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn write(&self, pc: &Computer, name: &str, text: &str) {
        let path = self.path(pc, name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// What somebody has who already uses this agent.
    fn fill(&self, pc: &Computer) {
        if let Some(text) = self.text {
            self.write(pc, text, &format!("Own rule for {}.\n", self.id));
        }
        if let Some((name, text)) = self.settings {
            self.write(pc, name, text);
        }
        if let Some(folder) = self.skill {
            let text = "---\nname: own\ndescription: My own skill.\n---\nDo it my way.\n";
            self.write(pc, &format!("{folder}/SKILL.md"), text);
        }
    }

    fn look(&self, pc: &Computer) -> Vec<String> {
        let answer = pc.ask("agents.look", json!({"id": self.id}));
        let found = answer["found"].as_array().unwrap().iter();
        let mut found: Vec<String> = found
            .map(|f| format!("{} {}", f["kind"], f["title"]).replace('"', ""))
            .collect();
        found.sort();
        found
    }
}

/// Everything in the person's folder, apart from the brain folder.
fn everything(pc: &Computer) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let user = pc.dir.path().join("user");
    let files = walkdir::WalkDir::new(&user).into_iter().map(Result::unwrap);
    files
        .filter(|f| !f.path().starts_with(user.join("Mytopus")))
        .map(|f| (f.path().into(), fs::read(f.path()).ok()))
        .collect()
}

fn computer() -> Computer {
    let pc = Computer::with(Known::default());
    pc.ask("setup.create", json!({"computer_name": "Desk"}));
    pc
}

const TOOL: &str = r#"{"type": "stdio", "command": "npx", "args": ["some-server"],
    "env": {"MODE": "fast", "FILES_KEY": {"secret": "files/FILES_KEY"}}}"#;

#[test]
fn every_agent_gets_the_brain_and_gives_it_back() {
    let pc = computer();
    let all = agents();
    all.iter().for_each(|agent| agent.fill(&pc));
    let before = everything(&pc);
    let found: Vec<Vec<String>> = all.iter().map(|agent| agent.look(&pc)).collect();

    pc.save("instruction", "Language", "Answer in German.");
    pc.save("fact", "Coffee", "No sugar in the coffee.");
    pc.save(
        "skill",
        "pdf",
        "---\nname: pdf\ndescription: PDF files\n---\nReads PDF files.",
    );
    pc.save("tool", "files", TOOL);
    let listed = pc.ask("agents.list", json!({}))["agents"].clone();
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), all.len());
    for agent in listed {
        assert_eq!(
            (&agent["installed"], &agent["connected"]),
            (&json!(true), &json!(false))
        );
    }

    // One after the other, so each one also has to get along with the files of the others.
    for agent in &all {
        pc.connect_agent(agent.id, &Computer::all_options());
    }
    pc.ask("agents.list", json!({}))["agents"]
        .as_array()
        .unwrap()
        .iter()
        .for_each(|agent| {
            assert_eq!(
                (&agent["connected"], &agent["outdated"]),
                (&json!(true), &json!(false)),
                "{agent}"
            );
        });
    for (agent, found) in all.iter().zip(&found) {
        if let Some(text) = agent.text {
            let text = agent.read(&pc, text);
            assert!(
                text.contains(&format!("Own rule for {}.", agent.id)),
                "{text}"
            );
            assert!(text.contains("Answer in German."), "{}: {text}", agent.id);
            assert!(
                text.contains("No sugar in the coffee."),
                "{}: {text}",
                agent.id
            );
        }
        if let Some((name, _)) = agent.settings {
            let text = agent.read(&pc, name);
            for part in ["mytopus", "run-tool", agent.id] {
                assert!(text.contains(part), "{}: {text}", agent.id);
            }
            assert!(agent.id == "dsh" || text.contains("own-program"), "{text}");
        }
        // Mytopus never takes its own things for those of the person.
        assert_eq!(&agent.look(&pc), found, "{}", agent.id);
    }

    // A change arrives everywhere, and nothing old is left.
    let id = pc.ask("items.list", json!({"kind": "fact"}))["items"][0]["id"].clone();
    pc.ask("items.delete", json!({"ids": [id]}));
    pc.save("fact", "Tea", "Milk goes in first.");
    pc.app.work_once();
    for agent in &all {
        if let Some(text) = agent.text {
            let text = agent.read(&pc, text);
            assert!(
                text.contains("Milk goes in first.") && !text.contains("sugar"),
                "{text}"
            );
        }
    }
    let connected = everything(&pc);
    pc.app.work_once();
    assert_eq!(everything(&pc), connected, "without news, no file changes");

    for agent in &all {
        pc.disconnect_agent(agent.id);
    }
    let after = everything(&pc);
    for (path, data) in &before {
        let now = after
            .get(path)
            .unwrap_or_else(|| panic!("{} is gone", path.display()));
        assert!(now == data, "{} is not as before", path.display());
    }
    let more: Vec<_> = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .collect();
    assert!(more.is_empty(), "left behind: {more:?}");
}

/// Somebody who connected an agent before this choice existed gets nothing new by an update. The
/// permission comes when they tick the box, and goes when they untick it.
#[test]
fn mytopus_without_asking() {
    let pc = computer();
    let all = agents();
    all.iter().for_each(|agent| agent.fill(&pc));
    let own = "{\n  \"permissions\": {\n    \"deny\": [\"mcp__mytopus__forget\"]\n  }\n}\n";
    let claude = &all[0];
    claude.write(&pc, ".claude/settings.json", own);
    let before = everything(&pc);
    let agent = |id: &str| {
        let list = pc.ask("agents.list", json!({}));
        let mut agents = list["agents"].as_array().unwrap().iter();
        agents.find(|agent| agent["id"] == id).unwrap().clone()
    };
    let can: Vec<String> = all.iter().map(|a| a.id.to_owned()).collect();
    let can = can
        .into_iter()
        .filter(|id| agent(id)["can_be_unasked"] == true);
    assert_eq!(can.collect::<Vec<_>>(), ["claude-code", "codex", "grok"]);
    let look = pc.ask("setup.look", json!({}));
    for shown in look["agents"].as_array().unwrap() {
        let id = shown["id"].as_str().unwrap();
        assert_eq!(shown["can_be_unasked"], agent(id)["can_be_unasked"], "{id}");
    }

    // As the settings of an older version say it: without a word about it.
    let mut old = Computer::all_options();
    old.as_object_mut().unwrap().remove("unasked");
    let settings = || claude.read(&pc, ".claude/settings.json");
    pc.connect_agent(claude.id, &old);
    assert_eq!(agent(claude.id)["options"]["unasked"], false);
    pc.app.work_once();
    let without = settings();
    assert!(!without.contains("mcp__mytopus__*"), "{without}");

    let request = json!({"id": claude.id, "options": Computer::all_options()});
    let preview = pc.ask("agents.preview", request);
    let changes = preview["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{preview}");
    assert_eq!(
        changes[0]["why"],
        "Lets Claude Code use Mytopus without asking"
    );
    pc.connect_agent(claude.id, &Computer::all_options());
    assert_eq!(agent(claude.id)["options"]["unasked"], true);
    let with = settings();
    assert!(with.contains("\"allow\": [\"mcp__mytopus__*\"]"), "{with}");
    assert!(with.contains("\"deny\": [\"mcp__mytopus__forget\"]"));

    // Taken back by hand in the agent, it does not come back by itself.
    claude.write(&pc, ".claude/settings.json", &without);
    pc.save("fact", "Tea", "Milk goes in first.");
    pc.app.work_once();
    assert_eq!(settings(), without);
    let notes = agent(claude.id)["notes"].to_string();
    assert!(notes.contains("switch it on again"), "{notes}");
    pc.connect_agent(claude.id, &old);
    pc.connect_agent(claude.id, &Computer::all_options());
    assert_eq!(settings(), with);
    pc.connect_agent(claude.id, &old);
    assert_eq!(settings(), without);

    // Where it has no effect, it is not remembered for later.
    pc.connect_agent("cursor", &Computer::all_options());
    assert_eq!(agent("cursor")["options"]["unasked"], false);
    pc.disconnect_agent("cursor");
    pc.disconnect_agent(claude.id);
    assert_eq!(everything(&pc), before);
}

/// What this is all for: the person worked with one agent, and goes on with the others.
#[test]
fn everything_from_one_agent_works_in_the_others() {
    let pc = computer();
    let all = agents();
    let [first, others @ ..] = &all;
    let login = ["sk", "live", "4242424242424242"].join("_");
    first.write(&pc, ".claude/CLAUDE.md", "Always answer in Dutch.\n");
    let text = "---\nname: tidy\ndescription: Tidies up.\n---\nSort by date.\n";
    first.write(&pc, ".claude/skills/tidy/SKILL.md", text);
    first.write(&pc, ".claude/skills/tidy/scripts/sort.py", "print(1)\n");
    let settings = json!({"mcpServers": {"files": {
        "type": "stdio", "command": "npx", "args": ["some-server"],
        "env": {"FILES_KEY": login, "MODE": "fast"},
    }}});
    first.write(&pc, ".claude.json", &settings.to_string());

    let answer = pc.ask("agents.look", json!({"id": first.id}));
    assert!(
        !answer.to_string().contains(&login),
        "a login is never shown"
    );
    let keys: Vec<&Value> = answer["found"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["key"])
        .collect();
    let request = json!({"id": first.id, "area": "personal", "keys": keys});
    let answer = pc.ask("agents.bring_in", request);
    assert_eq!(
        (&answer["saved"], &answer["skipped"]),
        (&json!(3), &json!([]))
    );
    let list = pc.ask("items.list", json!({})).to_string();
    assert!(!list.contains(&login), "a login never gets into the brain");

    for agent in others {
        let notes = pc.connect_agent(agent.id, &Computer::all_options());
        if agent.id == "hermes" {
            // It has a character of its own that an instruction file would replace.
            assert!(notes.to_string().contains("SOUL.md"), "{notes}");
        } else if agent.id == "opencode" {
            // It reads the instructions of Claude Code, as long as it has none of its own.
            assert!(notes.to_string().contains("CLAUDE.md"), "{notes}");
        } else if let Some(text) = agent.text {
            assert!(agent.read(&pc, text).contains("Always answer in Dutch."));
        }
        if let Some((name, _)) = agent.settings {
            // A new file of OpenCode has the simpler of its two names.
            let text = agent.read(&pc, name.trim_end_matches('c'));
            assert!(text.contains("files") && !text.contains(&login), "{text}");
        }
        // The login is asked for once per computer. Then it works for all agents.
        let ready = pc.app.ready_tool(agent.id, "files");
        if agent.id == others[0].id {
            assert!(ready.is_err());
            let secrets = pc.ask("secrets.list", json!({}));
            let name = &secrets["secrets"][0]["name"];
            pc.ask("secrets.set", json!({"name": name, "value": login}));
        }
        match pc.app.ready_tool(agent.id, "files") {
            Ok(Ready::Program { command, args, env }) => {
                assert_eq!(
                    (command.as_str(), args),
                    ("npx", vec!["some-server".to_owned()])
                );
                assert_eq!((&env["FILES_KEY"], env["MODE"].as_str()), (&login, "fast"));
            }
            Ok(Ready::Web { .. }) => panic!("it is a program"),
            Err(e) => panic!("{}: {e:?}", agent.id),
        }
    }
    let user = pc.dir.path().join("user");
    for folder in [".agents/skills", ".gemini/config/skills"] {
        for file in ["SKILL.md", "scripts/sort.py"] {
            assert!(
                user.join(folder).join("tidy").join(file).is_file(),
                "{folder} {file}"
            );
        }
    }
}

/// Cursor also reads the skills of Claude Code, so it gets no second copy of them. It needs one, in
/// the folder that several agents share, as soon as Claude Code has none any more.
#[test]
fn a_skill_stays_when_the_agent_that_has_it_leaves() {
    let pc = computer();
    for agent in agents() {
        if ["claude-code", "cursor"].contains(&agent.id) {
            agent.fill(&pc);
        }
    }
    let before = everything(&pc);
    let text = "---\nname: tidy\ndescription: Tidies up.\n---\nSort by date.\n";
    pc.save("skill", "tidy", text);
    let user = pc.dir.path().join("user");
    let has = |folder: &str| user.join(folder).join("skills/tidy/SKILL.md").is_file();

    pc.connect_agent("claude-code", &Computer::all_options());
    pc.connect_agent("cursor", &Computer::all_options());
    pc.app.work_once();
    assert_eq!((has(".claude"), has(".agents")), (true, false));
    pc.disconnect_agent("claude-code");
    pc.app.work_once();
    assert_eq!((has(".claude"), has(".agents")), (false, true));
    pc.connect_agent("claude-code", &Computer::all_options());
    pc.app.work_once();
    assert!(has(".claude"));
    pc.disconnect_agent("cursor");
    pc.disconnect_agent("claude-code");
    assert_eq!(everything(&pc), before);
}
